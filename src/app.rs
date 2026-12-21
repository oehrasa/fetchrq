use crate::aria2::Aria2;
use crate::engine::DownloadEngine;
use crate::model::{
    QueueItem, Settings, in_window, load_queue, load_settings, parse_hhmm, save_queue,
    save_settings, sha256_file,
};
use crate::services::{ChecksumSource, Notifier, VerificationLog};
use crate::tray::TrayAction;
use chrono::Local;
use egui::Color32;
use std::sync::Arc;
use std::sync::OnceLock;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

static START: OnceLock<Instant> = OnceLock::new();

pub fn mark_start() {
    let _ = START.set(Instant::now());
}

fn timing(label: &str) {
    if std::env::var_os("FETCHRQ_TIMING").is_some() {
        let ms = START.get().map(|t| t.elapsed().as_millis()).unwrap_or(0);
        eprintln!("[fetchrq timing] {label}: {ms} ms since start");
    }
}

#[derive(Clone, Debug)]
enum PendingAction {
    Suspend,
    Shutdown,
    /// Run a shell command (post-download hook, e.g. oehsync).
    Command(String),
}

impl PendingAction {
    fn label(&self) -> String {
        match self {
            PendingAction::Suspend => "suspend".into(),
            PendingAction::Shutdown => "shutdown".into(),
            PendingAction::Command(c) => format!("run `{c}`"),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
enum Tab {
    #[default]
    Details,
    Log,
    Schedule,
    Settings,
}

impl Tab {
    fn as_str(self) -> &'static str {
        match self {
            Tab::Details => "details",
            Tab::Log => "log",
            Tab::Schedule => "schedule",
            Tab::Settings => "settings",
        }
    }
    fn from_str(s: &str) -> Self {
        match s {
            "log" => Tab::Log,
            "schedule" => Tab::Schedule,
            "settings" => Tab::Settings,
            _ => Tab::Details,
        }
    }
}

pub struct FetchrqApp {
    settings: Settings,
    queue: Vec<QueueItem>,
    aria: Option<Box<dyn DownloadEngine>>,
    aria_error: Option<String>,
    new_url: String,
    new_hash: String,
    message: Option<(String, Instant)>,
    app_log: Vec<String>,
    engine_log: Vec<String>,
    selected: Option<usize>,
    last_tick: Instant,
    last_clip: String,
    clipboard: Option<arboard::Clipboard>,
    hash_tx: Sender<(u64, Option<String>)>,
    hash_rx: Receiver<(u64, Option<String>)>,
    resolve_tx: Sender<(u64, Option<(String, String)>)>,
    resolve_rx: Receiver<(u64, Option<(String, String)>)>,
    ipc_rx: Receiver<crate::ipc::IpcMsg>,
    _ipc: Option<crate::ipc::IpcServer>,
    finish_done: bool,
    pending_finish: Option<(PendingAction, Instant)>,
    _lock: Option<std::fs::File>,
    dirty: bool,
    tray_tx: Sender<TrayAction>,
    tray_rx: Receiver<TrayAction>,
    tray_spawned: bool,
    tray_available: bool,
    aria_rx: Option<Receiver<Result<Box<dyn DownloadEngine>, String>>>,
    /// Browser-added items waiting for the engine to come up.
    pending_start: Vec<u64>,
    checksum_source: Arc<dyn ChecksumSource>,
    vlog: Arc<dyn VerificationLog>,
    notifier: Arc<dyn Notifier>,
    window_visible: bool,
    quit_requested: bool,
    tab: Tab,
    show_settings: bool,
    show_shortcuts: bool,
    sort_col: usize,
    sort_asc: bool,
    /// Ctrl+N pressed: focus the URL field on the next frame.
    focus_add: bool,
    /// Item id awaiting a removal confirmation.
    confirm_remove: Option<u64>,
    total_speed: f64,
    last_save: Instant,
    dedupe_tx: Sender<(u64, Option<String>)>,
    dedupe_rx: Receiver<(u64, Option<String>)>,
    filter: String,
    scan_index: ScanIndex,
}

impl FetchrqApp {
    pub fn new(_cc: &eframe::CreationContext<'_>) -> Self {
        timing("ui initialized (eframe is up)");
        let settings = load_settings();
        let initial_tab = settings
            .tab
            .as_deref()
            .map(Tab::from_str)
            .unwrap_or_default();
        let mut queue = load_queue();
        // downloads from a previous run can't be reconciled to a live gid reliably
        for it in &mut queue {
            if matches!(it.state.as_str(), "downloading" | "verifying") {
                it.state = "paused".into();
            }
        }
        let (hash_tx, hash_rx) = channel();
        let (resolve_tx, resolve_rx) = channel();
        let (dedupe_tx, dedupe_rx) = channel();
        let lock = Self::take_lock();
        // Never start a second engine: another fetchrq instance owns the lock.
        let (aria, aria_error, aria_rx) = if lock.is_none() {
            (
                None,
                Some("fetchrq is already running (another instance holds the lock).".to_string()),
                None,
            )
        } else {
            // Start the engine off the UI thread so the window shows immediately.
            let (tx, rx) = channel();
            let s = settings.clone();
            std::thread::spawn(move || {
                let r = Aria2::start(&s)
                    .map(|a| Box::new(a) as Box<dyn DownloadEngine>)
                    .map_err(|e| format!("{e:#}"));
                let _ = tx.send(r);
            });
            (None, None, Some(rx))
        };
        let (tray_tx, tray_rx) = channel();
        let (ipc_tx, ipc_rx) = channel();
        let (checksum_source, vlog, notifier) = crate::services::default_services();
        let ipc = if lock.is_some() {
            crate::ipc::IpcServer::start(ipc_tx)
        } else {
            None
        };
        let app = Self {
            settings,
            queue,
            aria,
            aria_error,
            new_url: String::new(),
            new_hash: String::new(),
            message: None,
            app_log: Vec::new(),
            engine_log: Vec::new(),
            selected: None,
            last_tick: Instant::now() - Duration::from_secs(5),
            last_clip: String::new(),
            clipboard: arboard::Clipboard::new().ok(),
            hash_tx,
            hash_rx,
            resolve_tx,
            resolve_rx,
            ipc_rx,
            _ipc: ipc,
            finish_done: false,
            pending_finish: None,
            _lock: lock,
            dirty: false,
            tray_tx,
            tray_rx,
            tray_spawned: false,
            tray_available: false,
            aria_rx,
            pending_start: Vec::new(),
            checksum_source,
            vlog,
            notifier,
            window_visible: true,
            quit_requested: false,
            tab: initial_tab,
            show_settings: false,
            show_shortcuts: false,
            sort_col: usize::MAX,
            sort_asc: true,
            focus_add: false,
            confirm_remove: None,
            total_speed: 0.0,
            last_save: Instant::now() - Duration::from_secs(5),
            dedupe_tx,
            dedupe_rx,
            filter: String::new(),
            scan_index: std::sync::Arc::new(
                std::sync::Mutex::new(std::collections::HashMap::new()),
            ),
        };
        timing("FetchrqApp::new done");
        app
    }

    fn handle_tray(&mut self, ctx: &egui::Context) {
        while let Ok(action) = self.tray_rx.try_recv() {
            match action {
                TrayAction::ToggleWindow => {
                    self.window_visible = !self.window_visible;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(self.window_visible));
                    if self.window_visible {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                    }
                }
                TrayAction::PauseAll => {
                    if let Some(aria) = &self.aria {
                        let _ = aria.pause_all();
                        for it in &mut self.queue {
                            if it.state == "downloading" {
                                it.state = "paused".into();
                            }
                        }
                        self.dirty = true;
                    }
                }
                TrayAction::ResumeAll => {
                    if let Some(aria) = &self.aria {
                        let _ = aria.unpause_all();
                    }
                }
                TrayAction::Available(ok) => {
                    self.tray_available = ok;
                    timing(if ok { "tray ready" } else { "tray unavailable" });
                }
                TrayAction::Quit => {
                    self.quit_requested = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }
        // Closing the window hides to tray (unless there is no tray or we're quitting).
        if ctx.input(|i| i.viewport().close_requested())
            && !self.quit_requested
            && self.tray_available
        {
            {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
                self.window_visible = false;
            }
        }
    }

    fn take_lock() -> Option<std::fs::File> {
        use fs2::FileExt;
        let path = crate::model::config_dir().join("fetchrq.lock");
        let f = std::fs::File::create(path).ok()?;
        if f.try_lock_exclusive().is_ok() {
            Some(f)
        } else {
            None
        }
    }

    fn say(&mut self, m: impl Into<String>) {
        let m = m.into();
        self.app_log
            .push(format!("[{}] {m}", Local::now().format("%H:%M:%S")));
        if self.app_log.len() > 500 {
            self.app_log.remove(0);
        }
        self.message = Some((m, Instant::now()));
    }

    fn spawn_resolve(&self, id: u64, url: String) {
        let tx = self.resolve_tx.clone();
        let source = self.checksum_source.clone();
        std::thread::spawn(move || {
            let r = source.resolve(&url);
            let _ = tx.send((id, r));
        });
    }

    fn add_urls(&mut self) {
        let urls: Vec<String> = self
            .new_url
            .lines()
            .map(|l| l.trim())
            .filter(|l| l.starts_with("http") || l.starts_with("ftp"))
            .map(|s| s.to_string())
            .collect();
        if urls.is_empty() {
            self.say("No http(s) URL found to add");
            return;
        }
        let base = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64 * 1000)
            .unwrap_or(0);
        let hash = if self.new_hash.trim().is_empty() {
            None
        } else if urls.len() > 1 {
            self.say("SHA-256 ignored: it applies to a single file, but several URLs were added");
            None
        } else {
            Some(self.new_hash.trim().to_lowercase())
        };
        for (i, u) in urls.iter().enumerate() {
            self.queue.push(QueueItem::new(
                base + i as u64,
                u.clone(),
                self.settings.download_dir.clone(),
                hash.clone(),
            ));
        }
        // No hash given? Try to discover one from official APIs / sum files.
        if hash.is_none() {
            for it in self.queue.iter().rev().take(urls.len()) {
                self.spawn_resolve(it.id, it.url.clone());
            }
        }
        let n = urls.len();
        self.new_url.clear();
        self.new_hash.clear();
        self.finish_done = false;
        self.dirty = true;
        self.say(format!("Added {n} download(s)"));
    }

    /// Before adding/resuming: remember the remote size/ETag/Last-Modified, or
    /// refuse to resume if the remote file changed (partial data is then junk).
    fn validate_remote(&mut self, idx: usize) -> Result<(), String> {
        let url = self.queue[idx].url.clone();
        // Some servers refuse HEAD: then we simply have no metadata to compare.
        let Ok((size, etag, lm)) = crate::aria2::head_remote(&url) else {
            return Ok(());
        };
        let it = &self.queue[idx];
        let changed = crate::model::remote_changed(
            &(it.remote_size, it.etag.clone(), it.last_modified.clone()),
            &(size, etag.clone(), lm.clone()),
        );
        if changed {
            let gid = it.gid.clone();
            let path = it.file_path.clone();
            let it = &mut self.queue[idx];
            if let Some(p) = &path {
                let _ = std::fs::remove_file(p.as_str());
                let _ = std::fs::remove_file(format!("{p}.aria2"));
            }
            if let (Some(g), Some(aria)) = (gid, &self.aria) {
                let _ = aria.remove(&g);
            }
            it.gid = None;
            it.state = "error".into();
            it.remote_size = size;
            it.etag = etag;
            it.last_modified = lm;
            self.dirty = true;
            return Err(
                "remote file changed since the download started; partial data discarded".into(),
            );
        }
        let it = &mut self.queue[idx];
        it.remote_size = size.or(it.remote_size);
        it.etag = etag.or(it.etag.clone());
        it.last_modified = lm.or(it.last_modified.clone());
        self.dirty = true;
        Ok(())
    }

    /// Kick off the dedupe scan on a worker thread (never on the UI thread).
    /// Returns true when the item was handed to the worker.
    fn find_existing(&mut self, idx: usize) -> bool {
        let (hash, size, dir, id) = {
            let it = &self.queue[idx];
            (it.checksum.clone(), it.remote_size, it.dir.clone(), it.id)
        };
        let (Some(hash), Some(size)) = (hash, size) else {
            return false;
        };
        self.queue[idx].state = "checking".into();
        let tx = self.dedupe_tx.clone();
        let index = self.scan_index.clone();
        std::thread::spawn(move || {
            let found = scan_for_existing(&dir, size, &hash, &index);
            let _ = tx.send((id, found));
        });
        true
    }

    fn start_item(&mut self, idx: usize) {
        if self.aria.is_none() {
            self.say("Engine is still starting…");
            return;
        }
        // A resumed/partial download must still match the remote file.
        let has_partial = self.queue[idx].gid.is_some() || self.queue[idx].file_path.is_some();
        if has_partial {
            if let Err(e) = self.validate_remote(idx) {
                self.say(e);
                return;
            }
        } else if let Err(e) = self.validate_remote(idx) {
            // metadata is best-effort: a server without HEAD support shouldn't block us
            let _ = e;
        }
        // Content-addressed dedupe: don't fetch what we already have.
        // The scan runs on a worker thread (result handled in tick()).
        if self.queue[idx].gid.is_none() && self.find_existing(idx) {
            return;
        }
        self.start_item_now(idx);
    }

    /// The actual engine call, without checks (already validated/scan done).
    fn start_item_now(&mut self, idx: usize) {
        let Some(aria) = self.aria.as_ref() else {
            return;
        };
        let dir = self.queue[idx].dir.clone();
        let url = self.queue[idx].url.clone();
        let hash = self.queue[idx].checksum.clone();
        let gid = self.queue[idx].gid.clone();
        let r = match gid {
            Some(g) => aria.unpause(&g),
            None => match aria.add_uri(&url, &dir, hash.as_deref()) {
                Ok(g) => {
                    self.queue[idx].gid = Some(g);
                    Ok(())
                }
                Err(e) => Err(e),
            },
        };
        match r {
            Ok(()) => {
                self.queue[idx].state = "downloading".into();
                self.dirty = true;
            }
            Err(e) => self.say(format!("Start failed: {e:#}")),
        }
    }

    fn pause_item(&mut self, idx: usize) {
        if let (Some(aria), Some(g)) = (&self.aria, self.queue[idx].gid.clone()) {
            match aria.pause(&g) {
                Ok(()) => {
                    self.queue[idx].state = "paused".into();
                    self.dirty = true;
                }
                Err(e) => self.say(format!("Pause failed: {e:#}")),
            }
        }
    }

    fn remove_item(&mut self, idx: usize) {
        if let (Some(aria), Some(g)) = (&self.aria, self.queue[idx].gid.clone()) {
            let _ = aria.remove(&g);
        }
        if let Some(p) = &self.queue[idx].file_path {
            let _ = std::fs::remove_file(format!("{p}.aria2"));
        }
        self.queue.remove(idx);
        self.selected = None;
        self.dirty = true;
        self.say("Removed");
    }

    fn retry_item(&mut self, idx: usize) {
        if let (Some(aria), Some(g)) = (&self.aria, self.queue[idx].gid.clone()) {
            let _ = aria.remove(&g);
        }
        let partial = self.queue[idx].file_path.clone();
        if let Some(p) = partial {
            // Quarantine, never silently delete: keep the bad file for inspection.
            let qdir = crate::model::config_dir().join("quarantine");
            let _ = std::fs::create_dir_all(&qdir);
            let name = std::path::Path::new(&p)
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            let target = qdir.join(format!("{}-{name}", Local::now().format("%Y%m%d-%H%M%S")));
            if std::fs::rename(&p, &target).is_err() {
                let _ = std::fs::remove_file(p.as_str());
            } else {
                self.say(format!("Bad file quarantined: {}", target.display()));
            }
            let _ = std::fs::remove_file(format!("{p}.aria2"));
        }
        self.queue[idx].gid = None;
        self.queue[idx].retry_count += 1;
        self.queue[idx].state = "waiting".into();
        self.start_item(idx);
    }

    fn details_ui(&self, ui: &mut egui::Ui, i: usize) {
        let it = &self.queue[i];
        ui.separator();
        egui::CollapsingHeader::new("Details")
            .default_open(true)
            .show(ui, |ui| {
                let mut rows: Vec<(String, String)> = vec![
                    ("URL".into(), it.url.clone()),
                    ("State".into(), it.state.clone()),
                    ("GID".into(), it.gid.clone().unwrap_or_default()),
                    ("File".into(), it.file_path.clone().unwrap_or_default()),
                    (
                        "Expected SHA-256".into(),
                        it.checksum.clone().unwrap_or_default(),
                    ),
                    (
                        "Verified SHA-256".into(),
                        it.verified_hash.clone().unwrap_or_default(),
                    ),
                    (
                        "Remote size".into(),
                        it.remote_size.map(|s| s.to_string()).unwrap_or_default(),
                    ),
                    ("ETag".into(), it.etag.clone().unwrap_or_default()),
                    (
                        "Last-Modified".into(),
                        it.last_modified.clone().unwrap_or_default(),
                    ),
                    ("Retries".into(), it.retry_count.to_string()),
                ];
                if let Some(st) = &it.last_status {
                    for key in [
                        "status",
                        "connections",
                        "downloadSpeed",
                        "completedLength",
                        "totalLength",
                        "errorCode",
                        "errorMessage",
                    ] {
                        if let Some(v) = st.get(key) {
                            let val = v
                                .as_str()
                                .map(str::to_string)
                                .unwrap_or_else(|| v.to_string());
                            rows.push((key.into(), val));
                        }
                    }
                }
                egui::Grid::new("details")
                    .num_columns(2)
                    .striped(true)
                    .show(ui, |ui| {
                        for (k, v) in &rows {
                            if v.is_empty() {
                                continue;
                            }
                            ui.strong(k);
                            ui.label(v);
                            ui.end_row();
                        }
                    });
                ui.horizontal(|ui| {
                    if ui.button("Copy debug JSON").clicked() {
                        let j = serde_json::to_string_pretty(it).unwrap_or_default();
                        ui.ctx().copy_text(j);
                    }
                    if ui.button("Open aria2 log").clicked() {
                        let log = crate::model::config_dir().join("aria2.log");
                        let _ = std::process::Command::new("xdg-open").arg(log).spawn();
                    }
                });
            });
    }

    fn logs_ui(&self, ui: &mut egui::Ui) {
        ui.separator();
        egui::CollapsingHeader::new("App log")
            .default_open(false)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    if ui.button("Copy").clicked() {
                        ui.ctx().copy_text(self.app_log.join("\n"));
                    }
                });
                egui::ScrollArea::vertical()
                    .max_height(120.0)
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        for line in &self.app_log {
                            ui.monospace(line);
                        }
                    });
            });
        egui::CollapsingHeader::new("Engine log (aria2)")
            .default_open(false)
            .show(ui, |ui| {
                let path = crate::model::config_dir().join("aria2.log");
                ui.horizontal(|ui| {
                    if ui.button("Copy").clicked() {
                        ui.ctx().copy_text(self.engine_log.join("\n"));
                    }
                    if ui.button("Open file").clicked() {
                        let _ = std::process::Command::new("xdg-open").arg(&path).spawn();
                    }
                    if ui.button("Clear").clicked() {
                        let _ = std::fs::write(&path, "");
                    }
                });
                egui::ScrollArea::vertical()
                    .max_height(160.0)
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        for line in &self.engine_log {
                            ui.monospace(line);
                        }
                    });
            });
    }

    fn tick(&mut self, ctx: &egui::Context) {
        // Always keep the app ticking, even on throttled frames: otherwise no
        // further repaint is scheduled and the queue/scheduler would stall.
        ctx.request_repaint_after(Duration::from_millis(500));
        if self.last_tick.elapsed() < Duration::from_millis(1000) {
            return;
        }
        self.last_tick = Instant::now();

        // ---- deferred tray spawn (keeps D-Bus work off the startup path)
        if !self.tray_spawned && self._lock.is_some() {
            self.tray_spawned = true;
            let tx = self.tray_tx.clone();
            std::thread::spawn(move || match crate::tray::spawn(tx.clone()) {
                Some(_handle) => {
                    let _ = tx.send(TrayAction::Available(true));
                    loop {
                        std::thread::park();
                    }
                }
                None => {
                    let _ = tx.send(TrayAction::Available(false));
                }
            });
        }

        // ---- engine startup result from the background thread
        if let Some(rx) = self.aria_rx.take() {
            match rx.try_recv() {
                Ok(Ok(a)) => {
                    self.aria = Some(a);
                    self.aria_error = None;
                    timing("aria2 RPC ready");
                }
                Ok(Err(e)) => self.aria_error = Some(e),
                Err(std::sync::mpsc::TryRecvError::Empty) => self.aria_rx = Some(rx),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.aria_error = Some("engine startup thread died".into())
                }
            }
        }

        // ---- browser items held until the engine was ready
        if self.aria.is_some() && !self.pending_start.is_empty() {
            for id in std::mem::take(&mut self.pending_start) {
                if let Some(idx) = self.queue.iter().position(|q| q.id == id) {
                    self.start_item(idx);
                }
            }
        }

        // ---- poll aria2 status (one batched RPC for all active downloads)
        if let Some(aria) = &self.aria {
            let gids: Vec<String> = self
                .queue
                .iter()
                .filter(|q| {
                    q.gid.is_some()
                        && !matches!(q.state.as_str(), "complete" | "checksum-failed" | "error")
                })
                .map(|q| q.gid.clone().unwrap())
                .collect();
            let mut total_speed = 0.0;
            if !gids.is_empty() {
                let statuses = aria.tell_status_many(&gids).unwrap_or_default();
                for (gid, st) in gids.iter().zip(statuses) {
                    let Some(i) = self
                        .queue
                        .iter()
                        .position(|q| q.gid.as_deref() == Some(gid.as_str()))
                    else {
                        continue;
                    };
                    let status = st
                        .get("status")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    let done = st
                        .get("completedLength")
                        .and_then(|v| v.as_str())
                        .and_then(|s| s.parse::<f64>().ok())
                        .unwrap_or(0.0);
                    let total = st
                        .get("totalLength")
                        .and_then(|v| v.as_str())
                        .and_then(|s| s.parse::<f64>().ok())
                        .unwrap_or(0.0);
                    let speed = st
                        .get("downloadSpeed")
                        .and_then(|v| v.as_str())
                        .and_then(|s| s.parse::<f64>().ok())
                        .unwrap_or(0.0);
                    total_speed += speed;
                    self.queue[i].progress = if total > 0.0 {
                        (done / total) as f32
                    } else {
                        0.0
                    };
                    self.queue[i].speed = format!("{:.1} KB/s", speed / 1024.0);
                    if let Some(p) = st
                        .get("files")
                        .and_then(|f| f.get(0))
                        .and_then(|f| f.get("path"))
                        .and_then(|p| p.as_str())
                    {
                        self.queue[i].file_path = Some(p.to_string());
                    }
                    // raw JSON only for the selected row (keeps memory flat)
                    self.queue[i].last_status = if self.selected == Some(i) {
                        Some(st.clone())
                    } else {
                        None
                    };
                    match status.as_str() {
                        "active" => self.queue[i].state = "downloading".into(),
                        "waiting" => {
                            if self.queue[i].state != "scheduled" {
                                self.queue[i].state = "waiting".into();
                            }
                        }
                        "paused" => self.queue[i].state = "paused".into(),
                        "complete" => {
                            let cs = self.queue[i].checksum.clone();
                            let fp = self.queue[i].file_path.clone();
                            if !matches!(
                                self.queue[i].state.as_str(),
                                "verifying" | "complete" | "checksum-failed"
                            ) {
                                match (cs, fp) {
                                    (Some(exp), Some(path)) => {
                                        self.queue[i].state = "verifying".into();
                                        let id = self.queue[i].id;
                                        let tx = self.hash_tx.clone();
                                        std::thread::spawn(move || {
                                            let ok_hash =
                                                sha256_file(&path).ok().filter(|h| *h == exp);
                                            let _ = tx.send((id, ok_hash));
                                        });
                                    }
                                    _ => self.queue[i].state = "complete".into(),
                                }
                            }
                        }
                        "error" => {
                            let code = st.get("errorCode").and_then(|v| v.as_str()).unwrap_or("");
                            if code == "32" {
                                // aria2's own checksum check failed: same handling
                                // as our verifier (quarantine + one retry).
                                let cs = self.queue[i].checksum.clone();
                                let fp = self.queue[i].file_path.clone();
                                let id = self.queue[i].id;
                                let tx = self.hash_tx.clone();
                                if let (Some(exp), Some(path)) = (cs, fp) {
                                    self.queue[i].state = "verifying".into();
                                    std::thread::spawn(move || {
                                        let ok_hash = sha256_file(&path).ok().filter(|h| *h == exp);
                                        let _ = tx.send((id, ok_hash));
                                    });
                                } else {
                                    self.queue[i].state = "checksum-failed".into();
                                }
                            } else {
                                self.queue[i].state = "error".into();
                            }
                        }
                        "" => {
                            // gid unknown (e.g. aria2 restarted without its session):
                            // don't leave the item stuck forever.
                            self.queue[i].status_failures += 1;
                            if self.queue[i].status_failures >= 3 {
                                self.queue[i].gid = None;
                                self.queue[i].status_failures = 0;
                                if !matches!(
                                    self.queue[i].state.as_str(),
                                    "complete" | "checksum-failed" | "error"
                                ) {
                                    self.queue[i].state = "waiting".into();
                                }
                                self.dirty = true;
                            }
                        }
                        _ => {
                            self.queue[i].status_failures = 0;
                        }
                    }
                }
            }
            self.total_speed = total_speed;
        }

        // ---- checksum results
        while let Ok((id, hash)) = self.hash_rx.try_recv() {
            let Some(pos) = self.queue.iter().position(|q| q.id == id) else {
                continue;
            };
            match hash {
                Some(h) => {
                    self.queue[pos].state = "complete".into();
                    self.queue[pos].verified_hash = Some(h.clone());
                    let it = &self.queue[pos];
                    let path = it.file_path.clone().unwrap_or_default();
                    let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                    match self.vlog.append(&it.url, &path, size, &h) {
                        Ok(()) => self.say("Verified - appended to the signed verification log"),
                        Err(e) => self.say(format!("Verified, but log write failed: {e}")),
                    }
                    let name = path.rsplit('/').next().unwrap_or(&path).to_string();
                    self.notifier
                        .notify("fetchrq", &format!("Verified: {name}"));
                }
                None if self.queue[pos].retry_count == 0 => {
                    // one automatic retry from scratch: a bad partial is worthless
                    self.say("Checksum failed - retrying once from scratch");
                    self.retry_item(pos);
                }
                None => self.queue[pos].state = "checksum-failed".into(),
            }
            self.dirty = true;
        }

        // ---- discovered checksums (from release APIs / sum files)
        let mut messages: Vec<String> = Vec::new();
        while let Ok((id, found)) = self.resolve_rx.try_recv() {
            if let Some(it) = self.queue.iter_mut().find(|q| q.id == id) {
                match found {
                    Some((h, src)) if it.checksum.is_none() => {
                        messages.push(format!(
                            "Checksum found via {src}: {}…",
                            &h[..12.min(h.len())]
                        ));
                        it.checksum = Some(h);
                        self.dirty = true;
                    }
                    Some(_) => {}
                    None => messages.push(format!(
                        "No published checksum found for {} - it will NOT be verified",
                        crate::checksum::filename_of(&it.url)
                    )),
                }
            }
        }
        for m in messages {
            self.say(m);
        }

        // ---- browser connector requests (Firefox extension via native host)
        while let Ok(msg) = self.ipc_rx.try_recv() {
            match msg {
                crate::ipc::IpcMsg::Add {
                    url,
                    checksum,
                    filename,
                    reply,
                } => {
                    let _ = filename;
                    if url.is_empty() {
                        let _ = reply.send(serde_json::json!({"ok": false, "error": "empty url"}));
                        continue;
                    }
                    let id = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .map(|d| d.as_millis() as u64 * 1000)
                        .unwrap_or(0);
                    let it = QueueItem::new(
                        id,
                        url.clone(),
                        self.settings.download_dir.clone(),
                        checksum.clone(),
                    );
                    self.queue.push(it);
                    let idx = self.queue.len() - 1;
                    if self.settings.auto_start {
                        if self.aria.is_some() {
                            self.start_item(idx);
                        } else {
                            self.pending_start.push(id);
                        }
                    }
                    if checksum.is_none() {
                        self.spawn_resolve(id, url.clone());
                    }
                    self.finish_done = false;
                    self.dirty = true;
                    let _ = reply.send(serde_json::json!({"ok": true, "id": id}));
                    self.say(format!("Added from browser: {url}"));
                }
            }
        }

        // ---- dedupe scan results (worker thread, keeps the UI responsive)
        while let Ok((id, found)) = self.dedupe_rx.try_recv() {
            let Some(idx) = self.queue.iter().position(|q| q.id == id) else {
                continue;
            };
            match found {
                Some(path) => {
                    let hash = self.queue[idx].checksum.clone().unwrap_or_default();
                    let name = path.rsplit('/').next().unwrap_or(&path).to_string();
                    self.queue[idx].file_path = Some(path);
                    self.queue[idx].verified_hash = Some(hash);
                    self.queue[idx].state = "complete".into();
                    self.queue[idx].progress = 1.0;
                    self.dirty = true;
                    self.say(format!(
                        "Already present locally: {name} - skipped download"
                    ));
                    self.notifier
                        .notify("fetchrq", &format!("Already present: {name}"));
                }
                None => self.start_item_now(idx),
            }
        }

        // ---- scheduler
        // Start/stop only the items we manage; never pause_all/unpause_all,
        // which would override downloads the user paused by hand.
        let now = Local::now().time();
        let mut to_start: Vec<usize> = Vec::new();
        let mut to_stop: Vec<usize> = Vec::new();
        for i in 0..self.queue.len() {
            let it = &mut self.queue[i];
            let start = it.start_at.as_deref().and_then(parse_hhmm);
            let stop = it.stop_at.as_deref().and_then(parse_hhmm);
            if start.is_none() && stop.is_none() {
                continue;
            }
            let in_win = match (start, stop) {
                (Some(s), Some(e)) => in_window(now, s, e),
                (Some(s), None) => now >= s,
                (None, Some(e)) => now < e,
                (None, None) => false,
            };
            if in_win {
                if matches!(it.state.as_str(), "scheduled" | "waiting") {
                    it.state = "scheduled".into();
                    to_start.push(i);
                }
            } else if matches!(it.state.as_str(), "scheduled" | "downloading") {
                it.state = if it.daily {
                    "scheduled".into()
                } else {
                    "waiting".into()
                };
                to_stop.push(i);
            }
        }
        for i in to_stop {
            if self.queue[i].gid.is_some() {
                self.pause_item(i);
            }
        }
        if self.aria.is_some() {
            for i in to_start {
                self.start_item(i);
            }
        }

        // ---- clipboard (let-chains: single conditional, no nesting)
        if self.settings.clipboard
            && let Some(cb) = &mut self.clipboard
            && let Ok(t) = cb.get_text()
        {
            let t = t.trim().to_string();
            if t.starts_with("http") && t != self.last_clip && !self.new_url.contains(&t) {
                self.last_clip = t.clone();
                self.new_url = t.clone();
                self.say("URL captured from clipboard");
            }
        }

        // ---- finish action
        if !self.queue.is_empty() && self.queue.iter().all(|q| q.is_terminal()) && !self.finish_done
        {
            self.finish_done = true;
            let action = match self.settings.finish_action.as_str() {
                "suspend" => Some(PendingAction::Suspend),
                "shutdown" => Some(PendingAction::Shutdown),
                "command" if !self.settings.finish_command.trim().is_empty() => Some(
                    PendingAction::Command(self.settings.finish_command.trim().to_string()),
                ),
                _ => None,
            };
            match action {
                Some(a) => {
                    self.pending_finish = Some((a, Instant::now() + Duration::from_secs(30)));
                }
                None => {
                    self.notifier.notify("fetchrq", "All downloads finished");
                }
            }
        }

        // ---- pending finish countdown
        if let Some((action, deadline)) = self.pending_finish.clone()
            && Instant::now() >= deadline
        {
            match action {
                PendingAction::Suspend => {
                    let _ = std::process::Command::new("systemctl")
                        .arg("suspend")
                        .spawn();
                }
                PendingAction::Shutdown => {
                    let _ = std::process::Command::new("systemctl")
                        .arg("poweroff")
                        .spawn();
                }
                PendingAction::Command(cmd) => self.run_hook(&cmd),
            }
            self.pending_finish = None;
        }

        // ---- remember window size for the next launch
        if let Some(rect) = ctx.input(|i| i.viewport().inner_rect) {
            self.settings.window_size = Some([rect.width(), rect.height()]);
        }

        // ---- engine log tail for the Log view
        let log = crate::model::config_dir().join("aria2.log");
        if log.exists() {
            self.engine_log = crate::model::tail_lines(&log, 64 * 1024, 400);
        }

        if self.dirty && self.last_save.elapsed() >= Duration::from_secs(2) {
            save_queue(&self.queue);
            self.last_save = Instant::now();
            self.dirty = false;
        }
    }

    fn restart_engine(&mut self) {
        // Dropping the old engine kills its aria2 child; a new one reloads the
        // saved session file, so queued downloads resume.
        self.aria = None;
        self.aria_error = None;
        let (tx, rx) = channel();
        let s = self.settings.clone();
        std::thread::spawn(move || {
            let r = Aria2::start(&s)
                .map(|a| Box::new(a) as Box<dyn DownloadEngine>)
                .map_err(|e| format!("{e:#}"));
            let _ = tx.send(r);
        });
        self.aria_rx = Some(rx);
        self.say("Restarting engine…");
    }

    /// Run the post-download hook with context in the environment.
    fn run_hook(&mut self, cmd: &str) {
        let last = self.queue.iter().rev().find(|q| q.state == "complete");
        let file = last.and_then(|q| q.file_path.clone()).unwrap_or_default();
        let dir = std::path::Path::new(&file)
            .parent()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default();
        let hash = last
            .and_then(|q| q.verified_hash.clone())
            .unwrap_or_default();
        let log_path = crate::model::config_dir().join("hooks.log");
        crate::model::rotate_if_big(&log_path, 5 * 1024 * 1024);
        let mut c = std::process::Command::new("sh");
        c.arg("-c")
            .arg(cmd)
            .env("FETCHRQ_LAST_FILE", &file)
            .env("FETCHRQ_LAST_DIR", &dir)
            .env("FETCHRQ_LAST_HASH", &hash)
            .env("FETCHRQ_QUEUE_COUNT", self.queue.len().to_string());
        if let Ok(f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log_path)
            && let Ok(f2) = f.try_clone()
        {
            c.stdout(f).stderr(f2);
        }
        match c.spawn() {
            Ok(_) => self.say(format!("Hook started: {cmd} (log: {})", log_path.display())),
            Err(e) => self.say(format!("Hook failed: {e}")),
        }
    }

    fn schedule_ui(&mut self, ui: &mut egui::Ui) {
        let Some(i) = self.selected else {
            ui.label("Select a download to schedule it.");
            return;
        };
        if i >= self.queue.len() {
            return;
        }
        let mut changed = false;
        {
            let it = &mut self.queue[i];
            changed |= time_field(ui, "Start at", &mut it.start_at);
            changed |= time_field(ui, "Stop at", &mut it.stop_at);
            window_strip(ui, it.start_at.as_deref(), it.stop_at.as_deref());
            if ui.checkbox(&mut it.daily, "Repeat daily").changed() {
                changed = true;
            }
            if let (Some(a), Some(b)) = (
                it.start_at.as_deref().and_then(parse_hhmm),
                it.stop_at.as_deref().and_then(parse_hhmm),
            ) && a == b
            {
                ui.colored_label(
                    Color32::YELLOW,
                    "Start and stop are equal: the window is empty.",
                );
            }
        }
        if changed {
            self.dirty = true;
        }
        ui.separator();
        ui.label(
            "The scheduler runs while fetchrq is open. Leave the times empty for no schedule.",
        );
    }

    fn settings_ui(&mut self, ui: &mut egui::Ui) {
        let mut save = false;

        ui.heading("Location");
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.settings.download_dir)
                    .desired_width(280.0)
                    .hint_text("download folder"),
            )
            .changed()
            .then(|| save = true);
            if ui.button("Browse…").clicked()
                && let Ok(out) = std::process::Command::new("zenity")
                    .args(["--file-selection", "--directory", "--title=Download folder"])
                    .output()
                && out.status.success()
            {
                let p = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !p.is_empty() {
                    self.settings.download_dir = p;
                    save = true;
                }
            }
            if ui.button("Open").clicked() {
                let _ = std::process::Command::new("xdg-open")
                    .arg(&self.settings.download_dir)
                    .spawn();
            }
        });

        ui.separator();
        ui.heading("Engine");
        egui::Grid::new("engine_settings")
            .num_columns(2)
            .show(ui, |ui| {
                ui.label("Speed limit (KB/s)");
                let mut lim = self.settings.speed_limit_kb;
                if ui
                    .add(egui::DragValue::new(&mut lim).range(0..=100_000))
                    .changed()
                {
                    self.settings.speed_limit_kb = lim;
                    if let Some(a) = &self.aria {
                        let _ = a.set_speed_limit(lim);
                    }
                    save = true;
                }
                ui.end_row();
                ui.label("Connections");
                if ui
                    .add(egui::DragValue::new(&mut self.settings.connections).range(1..=32))
                    .changed()
                {
                    save = true;
                }
                ui.end_row();
                ui.label("Split");
                if ui
                    .add(egui::DragValue::new(&mut self.settings.split).range(1..=32))
                    .changed()
                {
                    save = true;
                }
                ui.end_row();
                ui.label("Max tries");
                if ui
                    .add(egui::DragValue::new(&mut self.settings.max_tries).range(1..=100))
                    .changed()
                {
                    save = true;
                }
                ui.end_row();
                ui.label("Retry wait (s)");
                if ui
                    .add(egui::DragValue::new(&mut self.settings.retry_wait).range(1..=600))
                    .changed()
                {
                    save = true;
                }
                ui.end_row();
            });
        ui.small("Connections, split, retries and speed limit apply to new downloads unless the engine is restarted.");
        if ui.button("Restart engine to apply").clicked() {
            self.restart_engine();
        }

        ui.separator();
        ui.heading("When the queue finishes");
        for a in ["notify", "suspend", "shutdown", "command"] {
            if ui
                .radio_value(&mut self.settings.finish_action, a.to_string(), a)
                .changed()
            {
                save = true;
            }
        }
        if self.settings.finish_action == "command" {
            if ui
                .add(
                    egui::TextEdit::singleline(&mut self.settings.finish_command)
                        .hint_text("shell command"),
                )
                .changed()
            {
                save = true;
            }
            if ui.button("Preset: oehsync fetch lyrics").clicked() {
                self.settings.finish_command = "fetch-lyrics \"$FETCHRQ_LAST_DIR\"".into();
                save = true;
            }
            ui.small(
                "Env: FETCHRQ_LAST_FILE, FETCHRQ_LAST_DIR, FETCHRQ_LAST_HASH, FETCHRQ_QUEUE_COUNT",
            );
        }

        ui.separator();
        ui.heading("Behaviour");
        if ui
            .checkbox(&mut self.settings.clipboard, "Clipboard monitor")
            .changed()
        {
            save = true;
        }
        if ui
            .checkbox(
                &mut self.settings.auto_start,
                "Auto-start browser downloads",
            )
            .changed()
        {
            save = true;
        }
        if ui
            .checkbox(
                &mut self.settings.debug_log,
                "aria2 debug log (next engine start)",
            )
            .changed()
        {
            save = true;
        }

        ui.separator();
        ui.heading("Integrity");
        ui.horizontal(|ui| {
            if ui.button("Verify verification log").clicked() {
                match self.vlog.verify() {
                    Ok(n) => self.say(format!("Verification log OK ({n} entries)")),
                    Err(e) => self.say(format!("Verification log FAILED: {e}")),
                }
            }
            if ui.button("Show log public key").clicked()
                && let Ok(k) = self.vlog.public_key()
            {
                self.say(format!("Log signing key: {k}"));
            }
        });

        if save {
            save_settings(&self.settings);
        }
    }
}

impl eframe::App for FetchrqApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.handle_tray(ctx);
        self.tick(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.handle_tray(&ctx);
        self.tick(&ctx);

        // ---- keyboard shortcuts (ignored while typing in a text field)
        let typing = ctx.egui_wants_keyboard_input();
        let (ctrl_n, space, del, ctrl_l) = ctx.input(|i| {
            (
                i.modifiers.command && i.key_pressed(egui::Key::N),
                !typing && i.key_pressed(egui::Key::Space),
                !typing && i.key_pressed(egui::Key::Delete),
                i.modifiers.command && i.key_pressed(egui::Key::L),
            )
        });
        if ctrl_n {
            self.focus_add = true;
        }
        if ctrl_l {
            self.tab = Tab::Log;
        }
        if space && let Some(i) = self.selected {
            if self
                .queue
                .get(i)
                .map(|q| q.state == "downloading")
                .unwrap_or(false)
            {
                self.pause_item(i);
            } else {
                self.start_item(i);
            }
        }
        if del
            && let Some(i) = self.selected
            && let Some(q) = self.queue.get(i)
        {
            self.confirm_remove = Some(q.id);
        }

        // ---- drag & drop: URLs as text/uri-list or a urls.txt file
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        if !dropped.is_empty() {
            let mut text = String::new();
            for f in dropped {
                // egui 0.38 exposes dropped files as path objects; text/uri-list
                // drops (dragging a link from a browser) are not read here.
                let path = f.path().to_path_buf();
                if path
                    .extension()
                    .map(|e| e == "txt" || e == "list")
                    .unwrap_or(false)
                {
                    text.push_str(&std::fs::read_to_string(&path).unwrap_or_default());
                    text.push('\n');
                }
            }
            let urls: Vec<&str> = text
                .lines()
                .map(str::trim)
                .filter(|l| l.starts_with("http") || l.starts_with("ftp"))
                .collect();
            if !urls.is_empty() {
                self.new_url = urls.join("\n");
                self.add_urls();
            } else {
                self.say("Dropped item had no URL I could use");
            }
        }

        // ---- toolbar
        egui::Panel::top("toolbar").show(ui, |ui| {
            ui.add_space(3.0);
            // Row 1: add a download
            ui.horizontal_wrapped(|ui| {
                let url_edit = ui.add(
                    egui::TextEdit::singleline(&mut self.new_url)
                        .desired_width(320.0)
                        .hint_text("https://… (multiple lines allowed)"),
                );
                if self.focus_add {
                    url_edit.request_focus();
                    self.focus_add = false;
                }
                ui.add(
                    egui::TextEdit::singleline(&mut self.new_hash)
                        .desired_width(140.0)
                        .hint_text("SHA-256 (optional)"),
                )
                .on_hover_text("Expected checksum: the download only completes if it matches");
                if ui
                    .button("➕ Add")
                    .on_hover_text("Add to the queue (Ctrl+N focuses this field)")
                    .clicked()
                {
                    self.add_urls();
                }
                ui.menu_button("📁 Folder", |ui| {
                    ui.label(&self.settings.download_dir);
                    if ui.button("Open in file manager").clicked() {
                        let _ = std::process::Command::new("xdg-open")
                            .arg(&self.settings.download_dir)
                            .spawn();
                    }
                });
            });
            // Row 2: act on the selection + queue actions
            ui.horizontal_wrapped(|ui| {
                let sel = self.selected;
                ui.add_enabled_ui(sel.is_some(), |ui| {
                    if ui.button("▶ Start").on_hover_text("Space").clicked()
                        && let Some(i) = sel
                    {
                        self.start_item(i);
                    }
                    if ui.button("⏸ Pause").clicked()
                        && let Some(i) = sel
                    {
                        self.pause_item(i);
                    }
                    if ui.button("⏹ Remove").on_hover_text("Delete").clicked()
                        && let Some(i) = sel
                        && let Some(q) = self.queue.get(i)
                    {
                        self.confirm_remove = Some(q.id);
                    }
                    if ui.button("↻ Retry").clicked()
                        && let Some(i) = sel
                    {
                        self.retry_item(i);
                    }
                    ui.menu_button("Open ▾", |ui| {
                        let path = sel
                            .and_then(|i| self.queue.get(i))
                            .and_then(|q| q.file_path.clone());
                        open_actions(ui, path.as_deref());
                    });
                });
                ui.separator();
                if ui.button("⏵⏵ Start all").clicked() {
                    if let Some(a) = &self.aria {
                        let _ = a.unpause_all();
                    }
                    for i in 0..self.queue.len() {
                        if matches!(
                            self.queue[i].state.as_str(),
                            "waiting" | "paused" | "scheduled" | "error"
                        ) {
                            self.start_item(i);
                        }
                    }
                }
                if ui.button("⏸⏸ Pause all").clicked() {
                    if let Some(a) = &self.aria {
                        let _ = a.pause_all();
                    }
                    for it in &mut self.queue {
                        if it.state == "downloading" {
                            it.state = "paused".into();
                        }
                    }
                    self.dirty = true;
                }
                ui.separator();
                ui.label("Filter:");
                ui.add(
                    egui::TextEdit::singleline(&mut self.filter)
                        .desired_width(170.0)
                        .hint_text("name, URL or state"),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("⚙ Settings").clicked() {
                        self.show_settings = true;
                    }
                    if ui.button("⌨").on_hover_text("Keyboard shortcuts").clicked() {
                        self.show_shortcuts = !self.show_shortcuts;
                    }
                });
            });
            ui.add_space(3.0);
        });

        // ---- status bar
        egui::Panel::bottom("statusbar").show(ui, |ui| {
            ui.horizontal(|ui| {
                let active = self
                    .queue
                    .iter()
                    .filter(|q| q.state == "downloading")
                    .count();
                let waiting = self
                    .queue
                    .iter()
                    .filter(|q| matches!(q.state.as_str(), "waiting" | "scheduled" | "paused"))
                    .count();
                let done = self.queue.iter().filter(|q| q.state == "complete").count();
                ui.label(format!(
                    "{active} active · {waiting} waiting · {done} done · ↓ {:.1} KB/s",
                    self.total_speed / 1024.0
                ));
                ui.separator();
                if let Some((msg, at)) = &self.message
                    && at.elapsed() < Duration::from_secs(6)
                {
                    ui.colored_label(Color32::LIGHT_BLUE, msg);
                }
                if let Some(e) = &self.aria_error {
                    ui.colored_label(Color32::RED, format!("engine: {e}"));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if let Some((action, deadline)) = self.pending_finish.clone() {
                        let left = deadline.saturating_duration_since(Instant::now()).as_secs();
                        if ui.button("Cancel").clicked() {
                            self.pending_finish = None;
                        }
                        ui.colored_label(Color32::RED, format!("{} in {left}s", action.label()));
                    }
                    ui.label(format!("limit {} KB/s", self.settings.speed_limit_kb));
                });
            });
        });

        // ---- right side panel with tabs
        egui::Panel::right("side_panel")
            .resizable(true)
            .default_size(380.0)
            .show(ui, |ui| {
                ui.add_space(3.0);
                ui.horizontal(|ui| {
                    for (t, label) in [
                        (Tab::Details, "Details"),
                        (Tab::Log, "Log"),
                        (Tab::Schedule, "Schedule"),
                    ] {
                        if ui.selectable_label(self.tab == t, label).clicked() {
                            self.tab = t;
                        }
                    }
                });
                ui.separator();
                egui::ScrollArea::vertical().show(ui, |ui| match self.tab {
                    Tab::Details => match self.selected {
                        Some(i) if i < self.queue.len() => self.details_ui(ui, i),
                        _ => {
                            ui.label("Select a download to see its details.");
                        }
                    },
                    Tab::Log => self.logs_ui(ui),
                    Tab::Schedule => self.schedule_ui(ui),
                    Tab::Settings => self.settings_ui(ui),
                });
            });

        // ---- queue
        egui::CentralPanel::default().show(ui, |ui| {
            if self.queue.is_empty() {
                ui.centered_and_justified(|ui| {
                    ui.label(
                        "No downloads. Paste a URL above and press Add, or send one from Firefox.",
                    );
                });
                return;
            }
            egui::ScrollArea::vertical()
                .max_height(320.0)
                .show(ui, |ui| {
                    egui::Grid::new("queue")
                        .num_columns(6)
                        .striped(true)
                        .min_col_width(60.0)
                        .show(ui, |ui| {
                            let arrow = |active: bool, asc: bool| {
                                if !active {
                                    ""
                                } else if asc {
                                    " ▲"
                                } else {
                                    " ▼"
                                }
                            };
                            if ui
                                .selectable_label(
                                    self.sort_col == 0,
                                    format!("File{}", arrow(self.sort_col == 0, self.sort_asc)),
                                )
                                .clicked()
                            {
                                if self.sort_col == 0 {
                                    self.sort_asc = !self.sort_asc;
                                } else {
                                    self.sort_col = 0;
                                    self.sort_asc = true;
                                }
                            }
                            if ui
                                .selectable_label(
                                    self.sort_col == 1,
                                    format!("State{}", arrow(self.sort_col == 1, self.sort_asc)),
                                )
                                .clicked()
                            {
                                if self.sort_col == 1 {
                                    self.sort_asc = !self.sort_asc;
                                } else {
                                    self.sort_col = 1;
                                    self.sort_asc = true;
                                }
                            }
                            ui.strong("Progress");
                            ui.strong("Speed");
                            ui.strong("Checksum");
                            ui.end_row();
                            let mut order: Vec<usize> = (0..self.queue.len()).collect();
                            if self.sort_col < 2 {
                                order.sort_by_key(|&i| match self.sort_col {
                                    0 => self.queue[i]
                                        .file_path
                                        .clone()
                                        .unwrap_or_else(|| self.queue[i].url.clone())
                                        .to_lowercase(),
                                    _ => self.queue[i].state.clone(),
                                });
                                if !self.sort_asc {
                                    order.reverse();
                                }
                            }
                            for i in order {
                                let (name, state, progress, speed, cs, path, url) = {
                                    let it = &self.queue[i];
                                    let name = it
                                        .file_path
                                        .as_deref()
                                        .and_then(|p| p.rsplit('/').next())
                                        .unwrap_or(&it.url)
                                        .to_string();
                                    let cs = match (&it.checksum, it.state.as_str()) {
                                        (None, _) => "–".to_string(),
                                        (Some(_), "complete") => "✅ OK".to_string(),
                                        (Some(_), "checksum-failed") => "❌ FAIL".to_string(),
                                        (Some(h), _) => format!("{}…", &h[..h.len().min(8)]),
                                    };
                                    (
                                        name,
                                        it.state.clone(),
                                        it.progress,
                                        it.speed.clone(),
                                        cs,
                                        it.file_path.clone(),
                                        it.url.clone(),
                                    )
                                };
                                let needle = self.filter.trim().to_lowercase();
                                if !needle.is_empty()
                                    && !format!("{name} {state} {url}")
                                        .to_lowercase()
                                        .contains(&needle)
                                {
                                    continue;
                                }
                                let short = if name.chars().count() > 52 {
                                    format!("{}…", name.chars().take(51).collect::<String>())
                                } else {
                                    name.clone()
                                };
                                let label = ui
                                    .selectable_label(self.selected == Some(i), short)
                                    .on_hover_text(&name);
                                if label.clicked() {
                                    self.selected = Some(i);
                                }
                                if label.double_clicked()
                                    && let Some(p) = &path
                                {
                                    let _ = std::process::Command::new("xdg-open").arg(p).spawn();
                                }
                                let mut ask_remove = false;
                                label.context_menu(|ui| {
                                    open_actions(ui, path.as_deref());
                                    ui.separator();
                                    if ui.button("Remove…").clicked() {
                                        ask_remove = true;
                                    }
                                });
                                if ask_remove {
                                    self.selected = Some(i);
                                    self.confirm_remove = Some(self.queue[i].id);
                                }
                                let state_color = match state.as_str() {
                                    "complete" => Color32::LIGHT_GREEN,
                                    "checksum-failed" | "error" => Color32::RED,
                                    "downloading" => Color32::LIGHT_BLUE,
                                    _ => Color32::GRAY,
                                };
                                ui.colored_label(
                                    state_color,
                                    format!("{} {}", state_icon(&state), state),
                                );
                                ui.add(
                                    egui::ProgressBar::new(progress)
                                        .text(format!("{:.0}%", progress * 100.0))
                                        .desired_width(140.0),
                                );
                                ui.label(&speed);
                                ui.label(cs);
                                ui.end_row();
                            }
                        });
                });
        });

        // ---- shortcut cheat-sheet
        if self.show_shortcuts {
            let mut open = true;
            egui::Window::new("Keyboard shortcuts")
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .show(&ctx, |ui| {
                    egui::Grid::new("shortcuts").num_columns(2).show(ui, |ui| {
                        for (k, d) in [
                            ("Ctrl+N", "Focus the URL field"),
                            ("Ctrl+L", "Open the Log tab"),
                            ("Space", "Start / pause the selected download"),
                            ("Delete", "Remove the selected download (asks first)"),
                        ] {
                            ui.monospace(k);
                            ui.label(d);
                            ui.end_row();
                        }
                    });
                });
            self.show_shortcuts = open;
        }

        // ---- settings dialog
        if self.show_settings {
            let mut open = true;
            egui::Window::new("Settings")
                .open(&mut open)
                .collapsible(false)
                .resizable(true)
                .default_width(440.0)
                .show(&ctx, |ui| self.settings_ui(ui));
            self.show_settings = open;
        }

        // ---- removal confirmation
        if let Some(id) = self.confirm_remove {
            let data = self.queue.iter().position(|q| q.id == id).map(|pos| {
                let q = &self.queue[pos];
                (pos, q.file_path.clone().unwrap_or_else(|| q.url.clone()))
            });
            match data {
                Some((pos, name)) => {
                    let mut open = true;
                    let mut action = 0u8; // 0 none, 1 remove, 2 cancel
                    egui::Window::new("Remove download?")
                        .collapsible(false)
                        .resizable(false)
                        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                        .open(&mut open)
                        .show(&ctx, |ui| {
                            ui.label(format!("Remove {name}?"));
                            ui.label("The downloaded file is not deleted.");
                            ui.horizontal(|ui| {
                                if ui.button("Remove").clicked() {
                                    action = 1;
                                }
                                if ui.button("Cancel").clicked() {
                                    action = 2;
                                }
                            });
                        });
                    if action == 1 {
                        self.remove_item(pos);
                        self.confirm_remove = None;
                    } else if action == 2 || !open {
                        self.confirm_remove = None;
                    }
                }
                None => self.confirm_remove = None,
            }
        }
    }

    fn on_exit(&mut self) {
        self.settings.tab = Some(self.tab.as_str().to_string());
        save_queue(&self.queue);
        save_settings(&self.settings);
    }
}

/// Shared "open file / open folder / copy path" actions (toolbar menu + row menu).
fn open_actions(ui: &mut egui::Ui, path: Option<&str>) {
    let exists = path
        .map(|p| std::path::Path::new(p).exists())
        .unwrap_or(false);
    if ui
        .add_enabled(exists, egui::Button::new("Open file"))
        .clicked()
        && let Some(p) = path
    {
        let _ = std::process::Command::new("xdg-open").arg(p).spawn();
    }
    if ui
        .add_enabled(exists, egui::Button::new("Open folder"))
        .clicked()
        && let Some(p) = path
        && let Some(dir) = std::path::Path::new(p).parent()
    {
        let _ = std::process::Command::new("xdg-open").arg(dir).spawn();
    }
    if ui
        .add_enabled(path.is_some(), egui::Button::new("Copy path"))
        .clicked()
        && let Some(p) = path
    {
        ui.ctx().copy_text(p.to_string());
    }
}

/// Per-directory `(path, size)` index, built once and reused.
pub type ScanIndex = std::sync::Arc<
    std::sync::Mutex<std::collections::HashMap<String, Vec<(std::path::PathBuf, u64)>>>,
>;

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

/// Small icon for a download state (the state strings are persisted as-is).
fn state_icon(state: &str) -> &'static str {
    match state {
        "downloading" => "⬇",
        "complete" => "✔",
        "checksum-failed" => "✖",
        "error" => "⚠",
        "paused" => "⏸",
        "scheduled" => "🕒",
        "verifying" => "🔎",
        "checking" => "…",
        _ => "•",
    }
}

/// Hour/minute picker with an enable checkbox for an "HH:MM" field.
fn time_field(ui: &mut egui::Ui, label: &str, value: &mut Option<String>) -> bool {
    use chrono::Timelike;
    let mut changed = false;
    let mut enabled = value.is_some();
    let (mut h, mut m) = value
        .as_deref()
        .and_then(parse_hhmm)
        .map(|t| (t.hour(), t.minute()))
        .unwrap_or((2, 0));
    ui.horizontal(|ui| {
        if ui.checkbox(&mut enabled, label).changed() {
            changed = true;
        }
        ui.add_enabled_ui(enabled, |ui| {
            if ui
                .add(egui::DragValue::new(&mut h).range(0..=23).suffix(" h"))
                .changed()
            {
                changed = true;
            }
            if ui
                .add(egui::DragValue::new(&mut m).range(0..=59).suffix(" min"))
                .changed()
            {
                changed = true;
            }
            ui.label(format!("{h:02}:{m:02}"));
        });
    });
    if changed {
        *value = if enabled {
            Some(format!("{h:02}:{m:02}"))
        } else {
            None
        };
    }
    changed
}

/// 24-hour bar with the scheduled window highlighted.
fn window_strip(ui: &mut egui::Ui, start: Option<&str>, stop: Option<&str>) {
    use chrono::Timelike;
    let (resp, painter) = ui.allocate_painter(
        egui::vec2(ui.available_width().min(320.0), 16.0),
        egui::Sense::hover(),
    );
    let rect = resp.rect;
    painter.rect_filled(rect, 3.0, Color32::from_gray(45));
    let (Some(s), Some(e)) = (start.and_then(parse_hhmm), stop.and_then(parse_hhmm)) else {
        return;
    };
    let frac = |t: chrono::NaiveTime| t.num_seconds_from_midnight() as f32 / 86400.0;
    let (a, b) = (frac(s), frac(e));
    let x = |f: f32| rect.left() + f * rect.width();
    let col = Color32::from_rgb(42, 161, 152);
    let band = |x0: f32, x1: f32| {
        painter.rect_filled(
            egui::Rect::from_min_max(egui::pos2(x0, rect.top()), egui::pos2(x1, rect.bottom())),
            3.0,
            col,
        )
    };
    if a <= b {
        band(x(a), x(b));
    } else {
        band(x(a), rect.right());
        band(rect.left(), x(b));
    }
}

#[cfg(test)]
mod ui_tests {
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
    fn tab_roundtrip() {
        for t in [Tab::Details, Tab::Log, Tab::Schedule, Tab::Settings] {
            assert_eq!(Tab::from_str(t.as_str()), t);
        }
        assert_eq!(Tab::from_str("nonsense"), Tab::Details);
    }
}
