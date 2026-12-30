//! Ad-hoc performance probes for the pure hot paths.
//!
//! Compiled only for tests and NOT part of the correctness gate. Detailed
//! timings are `#[ignore]`; run them with:
//!
//!     cargo test --release -- --ignored --nocapture
//!
//! The one non-ignored test is a loose catastrophic-regression guard: it only
//! fails if a linear hot path became quadratic or pathologically slow. The
//! bound is deliberately generous so slow CI machines never flake.

use crate::checksum::parse_sum_file;
use crate::model::{sha256_file, tail_lines};
use std::time::Instant;

const SUM_LINE: &str = "ec7a7bf20016d2fcc571f3ab677a153086d190c2a956fd15d85e822f48aabbec  linuxmint-27-cinnamon-64bit.iso";
const SUM_NAME: &str = "linuxmint-27-cinnamon-64bit.iso";
const SUM_HASH: &str = "ec7a7bf20016d2fcc571f3ab677a153086d190c2a956fd15d85e822f48aabbec";

#[test]
fn parse_sum_file_stays_linear() {
    // 20k lines; O(n) parsing is milliseconds. An accidental O(n^2) blows past
    // the (generous) bound and fails CI; normal slowness does not.
    let text = vec![SUM_LINE; 20_000].join("\n");
    let t = Instant::now();
    let got = parse_sum_file(&text, SUM_NAME);
    let elapsed = t.elapsed();
    assert_eq!(got.as_deref(), Some(SUM_HASH));
    assert!(
        elapsed.as_secs_f64() < 5.0,
        "parse_sum_file too slow: {elapsed:?}"
    );
}

#[test]
#[ignore]
fn bench_parse_sum_file() {
    let text = vec![SUM_LINE; 20_000].join("\n");
    let t = Instant::now();
    for _ in 0..20 {
        std::hint::black_box(parse_sum_file(&text, SUM_NAME));
    }
    println!("parse_sum_file (20k lines): {:?}", t.elapsed() / 20);
}

#[test]
#[ignore]
fn bench_sha256_file() {
    let dir = std::env::temp_dir().join(format!("fetchrq-bench-hash-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("data.bin");
    let mb = 8 * 1024 * 1024;
    std::fs::write(&path, vec![0u8; mb]).unwrap();
    let t = Instant::now();
    for _ in 0..3 {
        std::hint::black_box(sha256_file(path.to_str().unwrap()).unwrap());
    }
    let elapsed = t.elapsed();
    println!(
        "sha256_file ({} MiB x3): {elapsed:?} ({:.1} MiB/s)",
        mb / 1024 / 1024,
        (3.0 * mb as f64 / 1024.0 / 1024.0) / elapsed.as_secs_f64()
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
#[ignore]
fn bench_tail_lines() {
    let dir = std::env::temp_dir().join(format!("fetchrq-bench-tail-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("big.log");
    std::fs::write(&path, vec!["x".repeat(200); 50_000].join("\n")).unwrap();
    let t = Instant::now();
    for _ in 0..20 {
        std::hint::black_box(tail_lines(&path, 64 * 1024, 400));
    }
    println!(
        "tail_lines (~10 MiB log, last 64K/400 lines): {:?}",
        t.elapsed() / 20
    );
    let _ = std::fs::remove_dir_all(&dir);
}
