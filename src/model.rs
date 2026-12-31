use chrono::NaiveTime;
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::PathBuf;

/// Write `contents` to `path` atomically: write a sibling temp file, flush it to
/// disk, then rename over the target, so a crash can never leave half a file.
fn write_atomic(path: &std::path::Path, contents: &str) -> io::Result<()> {
    let mut tmp = path.as_os_str().to_os_string();
    tmp.push(".tmp");
    let tmp = std::path::PathBuf::from(tmp);
    {
        let mut f = File::create(&tmp)?;
        f.write_all(contents.as_bytes())?;
        f.sync_all()?;
    }
    fs::rename(&tmp, path)
}

pub fn config_dir() -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
    let dir = PathBuf::from(&home).join(".config/fetchrq");
    // One-time migration after the rename: keep queue, signed log and key.
    migrate_config_dir(&PathBuf::from(home).join(".config/qget"), &dir);
    let _ = fs::create_dir_all(&dir);
    dir
}

/// Copy `old` to `new` once, only when `new` doesn't exist yet.
pub fn migrate_config_dir(old: &std::path::Path, new: &std::path::Path) {
    if new.exists() || !old.exists() {
        return;
    }
    let _ = copy_dir(old, new);
}

fn copy_dir(src: &std::path::Path, dst: &std::path::Path) -> io::Result<()> {
    fs::create_dir_all(dst)?;
    for e in fs::read_dir(src)? {
        let e = e?;
        let to = dst.join(e.file_name());
        if e.file_type()?.is_dir() {
            copy_dir(&e.path(), &to)?;
        } else {
            fs::copy(e.path(), &to)?;
        }
    }
    Ok(())
}

/// Queue item lifecycle state. Persisted as a kebab-case string so existing
/// `queue.json` files ("complete", "checksum-failed", ...) stay readable.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "kebab-case")]
pub enum State {
    #[default]
    Waiting,
    Scheduled,
    Downloading,
    Paused,
    Verifying,
    Checking,
    Complete,
    ChecksumFailed,
    Error,
}

impl State {
    pub fn as_str(self) -> &'static str {
        match self {
            State::Waiting => "waiting",
            State::Scheduled => "scheduled",
            State::Downloading => "downloading",
            State::Paused => "paused",
            State::Verifying => "verifying",
            State::Checking => "checking",
            State::Complete => "complete",
            State::ChecksumFailed => "checksum-failed",
            State::Error => "error",
        }
    }
}

impl std::fmt::Display for State {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Why a download failed, so the UI can show a real, persisted reason instead
/// of a bare `error`/`checksum-failed` state.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum DownloadError {
    ChecksumMismatch,
    RemoteChanged,
    Engine { message: String },
    Other { message: String },
}

impl std::fmt::Display for DownloadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DownloadError::ChecksumMismatch => f.write_str("checksum mismatch"),
            DownloadError::RemoteChanged => {
                f.write_str("remote file changed since the download started")
            }
            DownloadError::Engine { message } => write!(f, "engine error: {message}"),
            DownloadError::Other { message } => f.write_str(message),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct QueueItem {
    pub id: u64,
    pub url: String,
    pub dir: String,
    #[serde(default)]
    pub checksum: Option<String>, // hex sha256
    #[serde(default)]
    pub gid: Option<String>,
    #[serde(default)]
    pub state: State,
    /// Reason for the last failure, if any (cleared on a fresh attempt).
    #[serde(default)]
    pub error: Option<DownloadError>,
    #[serde(default)]
    pub start_at: Option<String>, // "HH:MM"
    #[serde(default)]
    pub stop_at: Option<String>,
    #[serde(default)]
    pub daily: bool,
    #[serde(default)]
    pub retry_count: u32,
    /// Remote file metadata captured before the download, used to detect a
    /// changed file before resuming (like MDM's resume validator).
    #[serde(default)]
    pub remote_size: Option<u64>,
    #[serde(default)]
    pub etag: Option<String>,
    #[serde(default)]
    pub last_modified: Option<String>,
    // transient UI fields
    #[serde(skip)]
    pub progress: f32,
    #[serde(skip)]
    pub speed: String,
    #[serde(skip)]
    pub eta: String,
    #[serde(default)]
    pub file_path: Option<String>,
    #[serde(skip)]
    pub last_status: Option<crate::engine::DownloadStatus>,
    #[serde(default)]
    pub verified_hash: Option<String>,
    #[serde(skip)]
    pub status_failures: u32,
}

impl QueueItem {
    pub fn new(id: u64, url: String, dir: String, checksum: Option<String>) -> Self {
        Self {
            id,
            url,
            dir,
            checksum,
            gid: None,
            state: State::Waiting,
            error: None,
            start_at: None,
            stop_at: None,
            daily: false,
            retry_count: 0,
            remote_size: None,
            etag: None,
            last_modified: None,
            progress: 0.0,
            speed: String::new(),
            eta: String::new(),
            file_path: None,
            last_status: None,
            verified_hash: None,
            status_failures: 0,
        }
    }

    pub fn is_terminal(&self) -> bool {
        matches!(
            self.state,
            State::Complete | State::ChecksumFailed | State::Error
        )
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Settings {
    pub download_dir: String,
    pub connections: u32,
    pub split: u32,
    pub speed_limit_kb: u32, // 0 = unlimited
    pub max_tries: u32,
    pub retry_wait: u32,
    pub finish_action: String, // notify | suspend | shutdown | command
    /// Shell command run when the queue finishes (finish_action = "command").
    pub finish_command: String,
    pub clipboard: bool,
    /// Start downloads sent by the browser connector immediately.
    pub auto_start: bool,
    /// Start aria2 with a debug log (applies on next launch).
    pub debug_log: bool,
    /// Last window size, restored on launch.
    pub window_size: Option<[f32; 2]>,
    /// Last selected tab, restored on launch.
    pub tab: Option<String>,
    /// Master download window: when enabled, downloads only run inside it.
    pub global_schedule: bool,
    pub global_start_at: Option<String>,
    pub global_stop_at: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
        Self {
            download_dir: format!("{home}/Downloads"),
            connections: 8,
            split: 8,
            speed_limit_kb: 0,
            max_tries: 5,
            retry_wait: 5,
            finish_action: "notify".into(),
            finish_command: String::new(),
            clipboard: true,
            auto_start: true,
            debug_log: false,
            window_size: None,
            tab: None,
            global_schedule: false,
            global_start_at: None,
            global_stop_at: None,
        }
    }
}

pub fn load_settings() -> Settings {
    let path = config_dir().join("config.json");
    let mut s: Settings = fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    let home = std::env::var("HOME").unwrap_or_default();
    let migrated = migrate_download_dir(&s.download_dir, &home);
    if migrated != s.download_dir {
        // Persist the migration so the file matches what the app uses.
        s.download_dir = migrated;
        if let Ok(j) = serde_json::to_string_pretty(&s) {
            let _ = write_atomic(&config_dir().join("config.json"), &j);
        }
    }
    s
}

/// Rewrite the old ISO-specific default (`$HOME/Downloads/isos`) to the XDG
/// download folder. Any custom path is kept.
pub fn migrate_download_dir(stored: &str, home: &str) -> String {
    if stored == format!("{home}/Downloads/isos") {
        format!("{home}/Downloads")
    } else {
        stored.to_string()
    }
}

pub fn save_settings(s: &Settings) {
    let path = config_dir().join("config.json");
    if let Ok(j) = serde_json::to_string_pretty(s) {
        let _ = write_atomic(&path, &j);
    }
}

pub fn load_queue() -> Vec<QueueItem> {
    let path = config_dir().join("queue.json");
    fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save_queue(q: &[QueueItem]) {
    let path = config_dir().join("queue.json");
    if let Ok(j) = serde_json::to_string_pretty(q) {
        let _ = write_atomic(&path, &j);
    }
}

/// Write the queue to an arbitrary path (user-facing export).
pub fn export_queue(path: &std::path::Path, q: &[QueueItem]) -> Result<(), String> {
    let j = serde_json::to_string_pretty(q).map_err(|e| e.to_string())?;
    write_atomic(path, &j).map_err(|e| e.to_string())
}

/// Read a queue exported earlier.
pub fn import_queue_file(path: &std::path::Path) -> Result<Vec<QueueItem>, String> {
    let text = fs::read_to_string(path).map_err(|e| e.to_string())?;
    serde_json::from_str(&text).map_err(|e| e.to_string())
}

/// Find a non-terminal queue item with this URL, if any.
pub fn find_pending_url<'a>(queue: &'a [QueueItem], url: &str) -> Option<&'a QueueItem> {
    queue.iter().find(|q| q.url == url && !q.is_terminal())
}

/// True when a non-terminal item with this URL is already queued.
pub fn has_pending_url(queue: &[QueueItem], url: &str) -> bool {
    find_pending_url(queue, url).is_some()
}

/// Merge imported items into an existing queue: assign fresh ids starting at
/// `base_id`, reset runtime state, and skip URLs already queued (non-terminal).
/// Returns `(added, skipped)`.
pub fn merge_imported(
    queue: &mut Vec<QueueItem>,
    items: Vec<QueueItem>,
    base_id: u64,
) -> (usize, usize) {
    let mut added = 0;
    let mut skipped = 0;
    for (k, mut it) in items.into_iter().enumerate() {
        it.id = base_id + k as u64;
        it.gid = None;
        it.state = State::Waiting;
        it.progress = 0.0;
        it.file_path = None;
        it.verified_hash = None;
        it.eta.clear();
        it.error = None;
        if has_pending_url(queue, &it.url) {
            skipped += 1;
            continue;
        }
        queue.push(it);
        added += 1;
    }
    (added, skipped)
}

pub fn parse_hhmm(s: &str) -> Option<NaiveTime> {
    NaiveTime::parse_from_str(s.trim(), "%H:%M").ok()
}

/// True if `now` is inside the [start, stop) window (handles wrap past midnight).
pub fn in_window(now: NaiveTime, start: NaiveTime, stop: NaiveTime) -> bool {
    if start <= stop {
        now >= start && now < stop
    } else {
        now >= start || now < stop
    }
}

/// True when stored remote metadata and freshly fetched metadata disagree.
pub fn remote_changed(
    old: &(Option<u64>, Option<String>, Option<String>),
    new: &(Option<u64>, Option<String>, Option<String>),
) -> bool {
    (old.0.is_some() && new.0.is_some() && old.0 != new.0)
        || (old.1.is_some() && new.1.is_some() && old.1 != new.1)
        || (old.2.is_some() && new.2.is_some() && old.2 != new.2)
}

pub fn sha256_file(path: &str) -> io::Result<String> {
    use sha2::{Digest, Sha256};
    let mut f = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let digest = hasher.finalize();
    Ok(digest.iter().map(|b| format!("{b:02x}")).collect())
}

/// Read at most `max_bytes` from the end of `path` and return up to
/// `max_lines` complete lines (oldest first). Missing file = empty.
pub fn tail_lines(path: &std::path::Path, max_bytes: u64, max_lines: usize) -> Vec<String> {
    use std::io::{Seek, SeekFrom};
    let Ok(mut f) = File::open(path) else {
        return Vec::new();
    };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    let start = len.saturating_sub(max_bytes);
    if f.seek(SeekFrom::Start(start)).is_err() {
        return Vec::new();
    }
    let mut buf = String::new();
    let _ = f.read_to_string(&mut buf);
    let mut lines: Vec<String> = buf.lines().map(str::to_string).collect();
    // if we started mid-line, the first line is partial: drop it
    if start > 0 && !lines.is_empty() {
        lines.remove(0);
    }
    if lines.len() > max_lines {
        lines = lines.split_off(lines.len() - max_lines);
    }
    lines
}

/// Rotate `path` to `path.1` when it exceeds `max_bytes` (called before a new
/// log is opened, so logs never grow without bound).
pub fn rotate_if_big(path: &std::path::Path, max_bytes: u64) {
    let Ok(md) = std::fs::metadata(path) else {
        return;
    };
    if md.len() <= max_bytes {
        return;
    }
    let mut rotated = path.as_os_str().to_os_string();
    rotated.push(".1");
    let _ = std::fs::rename(path, std::path::PathBuf::from(rotated));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: &str) -> NaiveTime {
        parse_hhmm(s).unwrap()
    }

    #[test]
    fn state_serde_roundtrip() {
        for s in [
            State::Waiting,
            State::Scheduled,
            State::Downloading,
            State::Paused,
            State::Verifying,
            State::Checking,
            State::Complete,
            State::ChecksumFailed,
            State::Error,
        ] {
            let j = serde_json::to_string(&s).unwrap();
            assert_eq!(j, format!("\"{}\"", s.as_str()));
            let back: State = serde_json::from_str(&j).unwrap();
            assert_eq!(back, s);
        }
    }

    #[test]
    fn queue_export_import_roundtrip() {
        let dir = std::env::temp_dir().join(format!("fetchrq-qio-{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let path = dir.join("q.json");
        let mut q = QueueItem::new(1, "https://x/f.iso".into(), "/tmp".into(), None);
        q.state = State::Complete;
        export_queue(&path, std::slice::from_ref(&q)).unwrap();
        let back = import_queue_file(&path).unwrap();
        assert_eq!(back.len(), 1);
        assert_eq!(back[0].url, "https://x/f.iso");
        assert_eq!(back[0].state, State::Complete);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn error_serde_roundtrip() {
        for e in [
            DownloadError::ChecksumMismatch,
            DownloadError::RemoteChanged,
            DownloadError::Engine {
                message: "network down".into(),
            },
            DownloadError::Other {
                message: "start failed: x".into(),
            },
        ] {
            let j = serde_json::to_string(&e).unwrap();
            let back: DownloadError = serde_json::from_str(&j).unwrap();
            assert_eq!(back, e);
        }
    }

    #[test]
    fn pending_url_helpers() {
        let q = vec![QueueItem::new(1, "https://x/a".into(), "/tmp".into(), None)];
        assert!(has_pending_url(&q, "https://x/a"));
        assert!(!has_pending_url(&q, "https://x/b"));
        assert_eq!(find_pending_url(&q, "https://x/a").map(|i| i.id), Some(1));

        let mut done = QueueItem::new(2, "https://x/c".into(), "/tmp".into(), None);
        done.state = State::Complete;
        let q2 = vec![done];
        assert!(!has_pending_url(&q2, "https://x/c"));
    }

    #[test]
    fn merge_imported_resets_and_skips_duplicates() {
        let mut queue = vec![
            QueueItem::new(1, "https://x/dup.iso".into(), "/tmp".into(), None),
            {
                let mut it = QueueItem::new(2, "https://x/done.iso".into(), "/tmp".into(), None);
                it.state = State::Complete;
                it
            },
        ];
        let dup = QueueItem::new(50, "https://x/dup.iso".into(), "/tmp".into(), None);
        let mut done = QueueItem::new(51, "https://x/done.iso".into(), "/tmp".into(), None);
        done.state = State::Complete;
        done.gid = Some("g1".into());
        done.file_path = Some("/tmp/done.iso".into());
        done.verified_hash = Some("h".into());
        done.error = Some(DownloadError::ChecksumMismatch);
        let new = QueueItem::new(52, "https://x/new.iso".into(), "/tmp".into(), None);

        let (added, skipped) = merge_imported(&mut queue, vec![dup, done, new], 100);
        assert_eq!((added, skipped), (2, 1));
        assert_eq!(queue.len(), 4);

        let done_item = queue
            .iter()
            .find(|q| q.url == "https://x/done.iso" && q.id >= 100)
            .expect("imported done.iso should be added");
        assert_eq!(done_item.state, State::Waiting);
        assert!(done_item.gid.is_none());
        assert!(done_item.file_path.is_none());
        assert!(done_item.verified_hash.is_none());
        assert!(done_item.error.is_none());
        // ids follow the source order (index 1 for done.iso)
        assert_eq!(done_item.id, 101);
    }

    #[test]
    fn window_simple() {
        assert!(in_window(t("03:00"), t("02:00"), t("06:00")));
        assert!(!in_window(t("01:00"), t("02:00"), t("06:00")));
    }

    #[test]
    fn window_wraps_midnight() {
        assert!(in_window(t("23:30"), t("22:00"), t("02:00")));
        assert!(in_window(t("01:00"), t("22:00"), t("02:00")));
        assert!(!in_window(t("12:00"), t("22:00"), t("02:00")));
    }

    #[test]
    fn tail_lines_works() {
        let path = std::env::temp_dir().join(format!("fetchrq-tail-{}.log", std::process::id()));
        std::fs::write(&path, "a\nb\nc\nd\n").unwrap();
        assert_eq!(tail_lines(&path, 1 << 20, 10), vec!["a", "b", "c", "d"]);
        assert_eq!(tail_lines(&path, 1 << 20, 2), vec!["c", "d"]);
        assert_eq!(tail_lines(&path, 4, 10), vec!["d"]);
        let _ = std::fs::remove_file(&path);
        assert!(tail_lines(std::path::Path::new("/nonexistent/x"), 10, 10).is_empty());
    }

    #[test]
    fn config_dir_migration_copies_once() {
        let base = std::env::temp_dir().join(format!("fetchrq-mig-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let old = base.join("old");
        let new = base.join("new");
        fs::create_dir_all(old.join("sub")).unwrap();
        fs::write(old.join("config.json"), "{}").unwrap();
        fs::write(old.join("sub/x"), "y").unwrap();
        migrate_config_dir(&old, &new);
        assert!(new.join("config.json").exists());
        assert!(new.join("sub/x").exists());
        // A second call must never overwrite newer data.
        fs::write(new.join("config.json"), "{\"kept\":1}").unwrap();
        migrate_config_dir(&old, &new);
        assert_eq!(
            fs::read_to_string(new.join("config.json")).unwrap(),
            "{\"kept\":1}"
        );
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn download_dir_migration() {
        let home = "/home/u";
        assert_eq!(
            migrate_download_dir("/home/u/Downloads/isos", home),
            "/home/u/Downloads"
        );
        assert_eq!(
            migrate_download_dir("/home/u/Downloads", home),
            "/home/u/Downloads"
        );
        assert_eq!(migrate_download_dir("/data/dl", home), "/data/dl");
        assert_eq!(
            migrate_download_dir("/other/Downloads/isos", home),
            "/other/Downloads/isos"
        );
    }

    #[test]
    fn rotation_caps_logs() {
        let path = std::env::temp_dir().join(format!("fetchrq-rot-{}.log", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(format!("{}.1", path.display()));
        std::fs::write(&path, vec![b'x'; 100]).unwrap();
        rotate_if_big(&path, 10);
        assert!(!path.exists());
        assert!(std::path::PathBuf::from(format!("{}.1", path.display())).exists());
        std::fs::write(&path, b"tiny").unwrap();
        rotate_if_big(&path, 10);
        assert!(path.exists());
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(format!("{}.1", path.display()));
    }

    #[test]
    fn remote_change_detection() {
        let old = (
            Some(100u64),
            Some("\"a\"".to_string()),
            Some("Mon".to_string()),
        );
        // identical / unknown metadata is not a change
        assert!(!remote_changed(&old, &old));
        assert!(!remote_changed(&old, &(None, None, None)));
        // any differing known field is a change
        assert!(remote_changed(
            &old,
            &(Some(101), Some("\"a\"".into()), Some("Mon".into()))
        ));
        assert!(remote_changed(
            &old,
            &(Some(100), Some("\"b\"".into()), Some("Mon".into()))
        ));
        assert!(remote_changed(
            &old,
            &(Some(100), Some("\"a\"".into()), Some("Tue".into()))
        ));
    }
}
