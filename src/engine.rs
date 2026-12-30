//! Engine abstraction (Dependency Inversion).
//!
//! The UI depends on these narrow traits, not on aria2. `Aria2` implements
//! them today; another engine (e.g. a native Rust downloader) can be swapped
//! in without touching the UI. `MockEngine` is used by tests.

use anyhow::Result;

/// A typed snapshot of one download's status, so the UI never depends on the
/// engine's wire format (e.g. aria2's JSON shape).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DownloadStatus {
    pub status: String,
    pub connections: Option<u64>,
    pub download_speed: u64,
    pub completed_length: u64,
    pub total_length: u64,
    pub error_code: Option<String>,
    pub error_message: Option<String>,
    pub file_path: Option<String>,
}

impl DownloadStatus {
    /// Remaining time in seconds at the current speed, if known.
    pub fn eta_seconds(&self) -> Option<u64> {
        if self.download_speed == 0 || self.total_length == 0 {
            return None;
        }
        let remaining = self.total_length.saturating_sub(self.completed_length);
        Some(remaining / self.download_speed)
    }
}

/// Everything that changes the engine's state.
pub trait EngineControl {
    /// Add a download. `checksum` is an optional hex SHA-256.
    fn add_uri(&self, url: &str, dir: &str, checksum: Option<&str>) -> Result<String>;
    fn pause(&self, gid: &str) -> Result<()>;
    fn unpause(&self, gid: &str) -> Result<()>;
    /// Cancel a download. Implementations keep partial data on pause, but
    /// remove is allowed to discard it.
    fn remove(&self, gid: &str) -> Result<()>;
    fn pause_all(&self) -> Result<()>;
    fn unpause_all(&self) -> Result<()>;
    fn set_speed_limit(&self, kb_per_s: u32) -> Result<()>;
}

/// Everything that is only read.
pub trait EngineStatus {
    fn tell_status(&self, gid: &str) -> Result<DownloadStatus>;
    /// Batch status query. The default loops; engines can override with a
    /// single round trip (aria2 uses system.multicall).
    fn tell_status_many(&self, gids: &[String]) -> Result<Vec<DownloadStatus>> {
        gids.iter().map(|g| self.tell_status(g)).collect()
    }
}

/// Contract every engine must satisfy (see the contract test below).
///
/// - `pause` keeps partial data; `remove` may delete it
/// - unknown gids return `Err`, never panic
/// - `add_uri` returns the gid of the new download
pub trait DownloadEngine: EngineControl + EngineStatus + Send {}

impl<T: EngineControl + EngineStatus + Send> DownloadEngine for T {}

#[cfg(test)]
pub mod mock {
    use super::*;
    use std::collections::HashMap;
    use std::sync::Mutex;

    #[derive(Default)]
    pub struct MockEngine {
        pub downloads: Mutex<HashMap<String, DownloadStatus>>,
        pub paused: Mutex<bool>,
        pub next: Mutex<u32>,
        pub fail: Mutex<bool>,
    }

    impl EngineControl for MockEngine {
        fn add_uri(&self, url: &str, dir: &str, checksum: Option<&str>) -> Result<String> {
            if *self.fail.lock().unwrap() {
                anyhow::bail!("mock failure");
            }
            let mut n = self.next.lock().unwrap();
            *n += 1;
            let gid = format!("gid{n}");
            let _ = (url, dir, checksum);
            self.downloads.lock().unwrap().insert(
                gid.clone(),
                DownloadStatus {
                    status: "active".into(),
                    ..Default::default()
                },
            );
            Ok(gid)
        }
        fn pause(&self, gid: &str) -> Result<()> {
            self.downloads
                .lock()
                .unwrap()
                .get_mut(gid)
                .map(|s| s.status = "paused".into())
                .ok_or_else(|| anyhow::anyhow!("unknown gid"))
        }
        fn unpause(&self, gid: &str) -> Result<()> {
            self.downloads
                .lock()
                .unwrap()
                .get_mut(gid)
                .map(|s| s.status = "active".into())
                .ok_or_else(|| anyhow::anyhow!("unknown gid"))
        }
        fn remove(&self, gid: &str) -> Result<()> {
            self.downloads
                .lock()
                .unwrap()
                .remove(gid)
                .map(|_| ())
                .ok_or_else(|| anyhow::anyhow!("unknown gid"))
        }
        fn pause_all(&self) -> Result<()> {
            *self.paused.lock().unwrap() = true;
            Ok(())
        }
        fn unpause_all(&self) -> Result<()> {
            *self.paused.lock().unwrap() = false;
            Ok(())
        }
        fn set_speed_limit(&self, _kb: u32) -> Result<()> {
            Ok(())
        }
    }

    impl EngineStatus for MockEngine {
        fn tell_status(&self, gid: &str) -> Result<DownloadStatus> {
            self.downloads
                .lock()
                .unwrap()
                .get(gid)
                .cloned()
                .ok_or_else(|| anyhow::anyhow!("unknown gid"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::mock::MockEngine;
    use super::*;

    /// Liskov-style contract checks: same calls, same observable behaviour.
    fn contract<E: DownloadEngine>(e: &E) {
        let gid = e
            .add_uri("https://example.com/f.iso", "/tmp", None)
            .unwrap();
        assert_eq!(e.tell_status(&gid).unwrap().status, "active");
        e.pause(&gid).unwrap();
        assert_eq!(e.tell_status(&gid).unwrap().status, "paused");
        e.unpause(&gid).unwrap();
        assert_eq!(e.tell_status(&gid).unwrap().status, "active");
        let batch = e.tell_status_many(std::slice::from_ref(&gid)).unwrap();
        assert_eq!(batch.len(), 1);
        e.remove(&gid).unwrap();
        // unknown gid -> Err, never panic
        assert!(e.tell_status(&gid).is_err());
        assert!(e.pause(&gid).is_err());
        assert!(e.remove(&gid).is_err());
    }

    #[test]
    fn mock_satisfies_contract() {
        contract(&MockEngine::default());
    }
}
