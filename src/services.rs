//! Services the app depends on through narrow traits (Dependency Inversion):
//! checksum discovery, the signed verification log and notifications.

use std::sync::Arc;

pub trait ChecksumSource: Send + Sync {
    /// Returns `(sha256, source description)` when a published checksum is found.
    fn resolve(&self, url: &str) -> Option<(String, String)>;
}

/// Standard sources only: release APIs (GitHub digest) and SHA256SUMS-style
/// files next to the download. No HTML scraping.
pub struct StandardChecksumSource;

impl ChecksumSource for StandardChecksumSource {
    fn resolve(&self, url: &str) -> Option<(String, String)> {
        crate::checksum::resolve(url)
    }
}

pub trait VerificationLog: Send + Sync {
    fn append(&self, url: &str, file: &str, size: u64, sha256: &str) -> Result<(), String>;
    /// Verify the whole chain; returns the number of entries.
    fn verify(&self) -> Result<usize, String>;
    fn public_key(&self) -> Result<String, String>;
}

/// ed25519-signed, hash-chained log stored in the fetchrq config directory.
pub struct SignedLog {
    pub dir: std::path::PathBuf,
}

impl SignedLog {
    pub fn new() -> Self {
        Self {
            dir: crate::model::config_dir(),
        }
    }
}

impl VerificationLog for SignedLog {
    fn append(&self, url: &str, file: &str, size: u64, sha256: &str) -> Result<(), String> {
        crate::vlog::append_verified(&self.dir, url, file, size, sha256)
    }
    fn verify(&self) -> Result<usize, String> {
        crate::vlog::verify_log(&self.dir)
    }
    fn public_key(&self) -> Result<String, String> {
        crate::vlog::public_key(&self.dir)
    }
}

pub trait Notifier: Send + Sync {
    fn notify(&self, summary: &str, body: &str);
}

pub struct DesktopNotifier;

impl Notifier for DesktopNotifier {
    fn notify(&self, summary: &str, body: &str) {
        let _ = notify_rust::Notification::new()
            .summary(summary)
            .body(body)
            .show();
    }
}

pub type Services = (
    Arc<dyn ChecksumSource>,
    Arc<dyn VerificationLog>,
    Arc<dyn Notifier>,
);

/// The real implementations, grouped so they are easy to replace in tests.
pub fn default_services() -> Services {
    (
        Arc::new(StandardChecksumSource),
        Arc::new(SignedLog::new()),
        Arc::new(DesktopNotifier),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    struct FixedSource;
    impl ChecksumSource for FixedSource {
        fn resolve(&self, _url: &str) -> Option<(String, String)> {
            Some(("a".repeat(64), "test source".into()))
        }
    }

    struct RecordingNotifier(Mutex<Vec<String>>);
    impl Notifier for RecordingNotifier {
        fn notify(&self, summary: &str, body: &str) {
            self.0.lock().unwrap().push(format!("{summary}: {body}"));
        }
    }

    #[test]
    fn services_are_swappable() {
        let src: Arc<dyn ChecksumSource> = Arc::new(FixedSource);
        assert_eq!(src.resolve("https://x").unwrap().0.len(), 64);

        let n = Arc::new(RecordingNotifier(Mutex::new(Vec::new())));
        n.notify("fetchrq", "done");
        assert_eq!(n.0.lock().unwrap().as_slice(), ["fetchrq: done"]);
    }
}
