# Benchmarks

Performance probes for the pure hot paths. fetchrq is mostly network/disk
bound (aria2 downloads, HEAD requests, hashing), so these cover the CPU-side
helpers only.

## How to run

```bash
# Detailed timings (ignored by default)
cargo test --release -- --ignored --nocapture perf

# The non-ignored catastrophic-regression guard runs with the normal suite
cargo test perf::parse_sum_file_stays_linear
```

The harness lives in `src/perf.rs`.

## Methodology checklist

A benchmark result is only useful if it is reproducible. Every recorded run
should state:

1. **Reproducibility block** — commit hash, toolchain (`rustc --version`),
   build profile (`--release`), OS/kernel, CPU, core count, and the exact
   command used.
2. **Metric definition** — what is measured, its unit, and the aggregation
   (mean/median of N iterations), including warmup/iteration count.
3. **Fixed workload** — deterministic inputs (sizes, line counts, file content)
   so runs can be compared.
4. **Noise control** — note CPU governor, background load, and whether threads
   were pinned; separate CPU-bound from I/O-bound measurements.
5. **Baseline + regression policy** — compare against a recorded baseline; do
   not gate CI on wall-clock timings.
6. **Storage** — record each run here with its commit and environment.

## Environment (latest run)

| Field | Value |
| --- | --- |
| Commit | `70a33af` |
| Date | 2026-12-30 |
| Toolchain | `rustc 1.97.1`, `cargo 1.97.1` |
| Profile | `--release` |
| OS / kernel | Linux 7.0.0-56-generic x86_64 |
| CPU | AMD A9-9425 RADEON R5 (2 cores) |
| Command | `cargo test --release -- --ignored --nocapture perf` |

## Results (latest run)

| Benchmark | Workload | Result |
| --- | --- | --- |
| `parse_sum_file` | 20,000-line checksum file, mean of 20 parses | **2.2 µs / parse** |
| `tail_lines` | ~10 MiB log, read last 64 KiB / up to 400 lines, mean of 20 | **87.9 µs** |
| `sha256_file` | 8 MiB file ×3, total | **155.6 ms** (~154 MiB/s) |

Notes:
- `sha256_file` is I/O-bound; these runs likely had the file in the page cache.
- Wall-clock numbers on this machine vary with load/governor; earlier runs
  measured different `sha256_file` throughput. Treat as indicative and repeat
  for precision.

## Regression policy

- The non-ignored `parse_sum_file_stays_linear` test asserts 20,000 lines parse
  under a generous bound (< 5 s). It catches an accidental O(n²) regression
  without making CI flaky.
- Detailed benchmarks are **not** part of the CI gate; run them on a quiet
  machine and record the result here.

## Known limits

- No micro-optimizations are applied; the goal is to catch regressions, not to
  squeeze throughput on paths that are not the bottleneck.
- The GUI frame loop and aria2 RPC paths are not benchmarked (they are
  event/network driven).
