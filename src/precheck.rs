//! Off-UI-thread validation + content-addressed dedupe for a queued download.
//!
//! `run_precheck` does the network/disk work (HEAD + local scan); `decide_precheck`
//! is the pure decision step so it can be unit-tested with a fake HEAD result.

use crate::aria2::RemoteMeta;

/// A local file with the expected size and SHA-256 (content-addressed dedupe).
pub type ScanIndex = std::sync::Arc<
    std::sync::Mutex<std::collections::HashMap<String, Vec<(std::path::PathBuf, u64)>>>,
>;

/// Result of the off-UI-thread validation + dedupe pass for one item.
pub struct PrecheckOutcome {
    /// Remote HEAD metadata fetched now (None when the server has no HEAD).
    pub meta: Option<RemoteMeta>,
    /// True when stored metadata and freshly fetched metadata disagree.
    pub changed: bool,
    /// A local file that already matches the expected size + SHA-256, if any.
    pub existing: Option<String>,
}

/// Worker: HEAD the remote file (best-effort) and decide what to do with it.
pub fn run_precheck(
    url: String,
    dir: String,
    checksum: Option<String>,
    old: (Option<u64>, Option<String>, Option<String>),
    gid_is_some: bool,
    index: ScanIndex,
) -> PrecheckOutcome {
    let meta = crate::aria2::head_remote(&url).ok();
    decide_precheck(meta, old, checksum, gid_is_some, &dir, index)
}

/// Pure decision step (no I/O of its own) so it can be unit-tested with a fake
/// HEAD result. `meta` is the freshly fetched HEAD metadata, `None` when the
/// server refused HEAD or was unreachable.
pub fn decide_precheck(
    meta: Option<RemoteMeta>,
    old: (Option<u64>, Option<String>, Option<String>),
    checksum: Option<String>,
    gid_is_some: bool,
    dir: &str,
    index: ScanIndex,
) -> PrecheckOutcome {
    let changed = meta
        .as_ref()
        .map(|(size, etag, lm)| {
            crate::model::remote_changed(&old, &(*size, etag.clone(), lm.clone()))
        })
        .unwrap_or(false);
    if changed {
        return PrecheckOutcome {
            meta,
            changed: true,
            existing: None,
        };
    }
    // Content-addressed dedupe: don't fetch what we already have locally.
    let mut existing = None;
    if !gid_is_some && let Some(hash) = checksum {
        let size = meta.as_ref().and_then(|(s, _, _)| *s).or(old.0);
        if let Some(size) = size {
            existing = scan_for_existing(dir, size, &hash, &index);
        }
    }
    PrecheckOutcome {
        meta,
        changed: false,
        existing,
    }
}

/// Look for a local file with the expected size and SHA-256.
/// Bounded: max 200 folders per index build, max 20 size-matching candidates hashed.
fn scan_for_existing(dir: &str, size: u64, hash: &str, index: &ScanIndex) -> Option<String> {
    let candidates: Vec<std::path::PathBuf> = {
        let mut idx = index.lock().unwrap();
        let entries = idx.entry(dir.to_string()).or_insert_with(|| {
            let mut out = Vec::new();
            let mut stack = vec![std::path::PathBuf::from(dir)];
            while let Some(d) = stack.pop() {
                let Ok(rd) = std::fs::read_dir(&d) else {
                    continue;
                };
                for e in rd.flatten() {
                    let p = e.path();
                    if p.is_dir() {
                        if stack.len() < 200 {
                            stack.push(p);
                        }
                        continue;
                    }
                    if let Ok(md) = e.metadata() {
                        out.push((p, md.len()));
                    }
                }
            }
            out
        });
        entries
            .iter()
            .filter(|(_, len)| *len == size)
            .take(21)
            .map(|(p, _)| p.clone())
            .collect()
    };
    if candidates.len() > 20 {
        return None;
    }
    for p in candidates {
        if let Ok(h) = crate::model::sha256_file(&p.to_string_lossy())
            && h == hash
        {
            return Some(p.to_string_lossy().to_string());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scan_finds_matching_file() {
        let dir = std::env::temp_dir().join(format!("fetchrq-scan-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        let content = b"hello fetchrq";
        std::fs::write(dir.join("sub/a.bin"), content).unwrap();
        std::fs::write(dir.join("b.bin"), b"other").unwrap();
        let h = crate::model::sha256_file(dir.join("sub/a.bin").to_str().unwrap()).unwrap();
        let index: ScanIndex = Default::default();
        let found = scan_for_existing(dir.to_str().unwrap(), content.len() as u64, &h, &index);
        assert_eq!(
            found,
            Some(dir.join("sub/a.bin").to_string_lossy().to_string())
        );
        assert_eq!(
            scan_for_existing(
                dir.to_str().unwrap(),
                content.len() as u64,
                &"0".repeat(64),
                &index
            ),
            None
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn scan_is_bounded() {
        let dir = std::env::temp_dir().join(format!("fetchrq-scan-cap-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for i in 0..21 {
            std::fs::write(dir.join(format!("f{i}.bin")), b"same-size!").unwrap();
        }
        // 21 same-size candidates exceed the cap of 20 -> give up (None)
        let index: ScanIndex = Default::default();
        assert_eq!(
            scan_for_existing(dir.to_str().unwrap(), 10, &"0".repeat(64), &index),
            None
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn precheck_reports_remote_change() {
        let old = (
            Some(100u64),
            Some("\"a\"".to_string()),
            Some("Mon".to_string()),
        );
        let meta = Some((
            Some(101u64),
            Some("\"a\"".to_string()),
            Some("Mon".to_string()),
        ));
        let out = decide_precheck(meta, old, None, true, "/tmp", Default::default());
        assert!(out.changed);
        assert!(out.existing.is_none());
        // Tell the caller the new metadata so it can be stored.
        assert_eq!(out.meta.as_ref().and_then(|m| m.0), Some(101));
    }

    #[test]
    fn precheck_dedupes_existing_file() {
        let dir = std::env::temp_dir().join(format!("fetchrq-precheck-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let content = b"already here";
        let path = dir.join("a.bin");
        std::fs::write(&path, content).unwrap();
        let h = crate::model::sha256_file(path.to_str().unwrap()).unwrap();
        let meta = Some((Some(content.len() as u64), None, None));
        let out = decide_precheck(
            meta,
            (None, None, None),
            Some(h),
            false,
            dir.to_str().unwrap(),
            Default::default(),
        );
        assert!(!out.changed);
        assert_eq!(out.existing, Some(path.to_string_lossy().to_string()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn precheck_skips_dedupe_for_resumed_item() {
        let dir = std::env::temp_dir().join(format!("fetchrq-precheck-gid-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let content = b"already here";
        let path = dir.join("a.bin");
        std::fs::write(&path, content).unwrap();
        let h = crate::model::sha256_file(path.to_str().unwrap()).unwrap();
        let meta = Some((Some(content.len() as u64), None, None));
        // gid_is_some = true: a resumed item must not be skipped by dedupe.
        let out = decide_precheck(
            meta,
            (None, None, None),
            Some(h),
            true,
            dir.to_str().unwrap(),
            Default::default(),
        );
        assert!(!out.changed);
        assert!(out.existing.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn precheck_no_head_uses_stored_size() {
        // HEAD failed (None) -> not a change, and dedupe falls back to the
        // stored remote size instead of the missing HEAD size.
        let dir =
            std::env::temp_dir().join(format!("fetchrq-precheck-nohead-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let content = b"already here";
        let path = dir.join("a.bin");
        std::fs::write(&path, content).unwrap();
        let h = crate::model::sha256_file(path.to_str().unwrap()).unwrap();
        let out = decide_precheck(
            None,
            (Some(content.len() as u64), None, None),
            Some(h),
            false,
            dir.to_str().unwrap(),
            Default::default(),
        );
        assert!(!out.changed);
        assert_eq!(out.existing, Some(path.to_string_lossy().to_string()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Minimal HTTP/1.1 responder on an ephemeral localhost port. Each entry in
    /// `responses` is a complete response (status line + headers + blank line),
    /// served in order, one per accepted connection.
    fn spawn_http(responses: Vec<String>) -> u16 {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for resp in responses {
                let Ok((mut stream, _)) = listener.accept() else {
                    break;
                };
                let mut buf = [0u8; 4096];
                let _ = stream.read(&mut buf);
                let _ = stream.write_all(resp.as_bytes());
                let _ = stream.flush();
            }
        });
        port
    }

    /// A text `200 OK` response with the three headers `head_remote` reads.
    fn ok_response(size: u64, etag: &str, last_modified: &str) -> String {
        format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {size}\r\nETag: {etag}\r\nLast-Modified: {last_modified}\r\nConnection: close\r\n\r\n"
        )
    }

    #[test]
    fn head_remote_then_precheck_end_to_end() {
        // HEAD returns metadata identical to what was stored -> no change.
        let port = spawn_http(vec![ok_response(
            1024,
            "\"abc\"",
            "Mon, 01 Jan 2024 00:00:00 GMT",
        )]);
        let url = format!("http://127.0.0.1:{port}/file.bin");

        let meta = crate::aria2::head_remote(&url).expect("HEAD should succeed");
        assert_eq!(meta.0, Some(1024));
        assert_eq!(meta.1.as_deref(), Some("\"abc\""));
        assert_eq!(meta.2.as_deref(), Some("Mon, 01 Jan 2024 00:00:00 GMT"));

        let stored = (
            Some(1024u64),
            Some("\"abc\"".to_string()),
            Some("Mon, 01 Jan 2024 00:00:00 GMT".to_string()),
        );
        let out = decide_precheck(Some(meta), stored, None, false, "/tmp", Default::default());
        assert!(!out.changed);
    }

    #[test]
    fn head_remote_detects_changed_remote_end_to_end() {
        // The server now reports a different size than was stored -> change.
        let port = spawn_http(vec![ok_response(
            2048,
            "\"abc\"",
            "Mon, 01 Jan 2024 00:00:00 GMT",
        )]);
        let url = format!("http://127.0.0.1:{port}/file.bin");

        let meta = crate::aria2::head_remote(&url).expect("HEAD should succeed");
        assert_eq!(meta.0, Some(2048));

        let stored = (
            Some(1024u64),
            Some("\"abc\"".to_string()),
            Some("Mon, 01 Jan 2024 00:00:00 GMT".to_string()),
        );
        let out = decide_precheck(Some(meta), stored, None, true, "/tmp", Default::default());
        assert!(out.changed);
    }
}
