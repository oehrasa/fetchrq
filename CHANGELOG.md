# Changelog

## 0.1.1 (2027-01-02)

### Added
- Release workflow (`.github/workflows/release.yml`) and `scripts/package.sh`:
  builds and publishes `.deb`, AppImage, tarball and `SHA256SUMS` on `v*` tags
- App icon installed by desktop entry and packages (`Icon=fetchrq`)

### Changed
- Bumped zbus to 5.19.3 / 6.12.0 (RUSTSEC-2026-0752)
- Release profile strips symbols
- `install-firefox-host.sh` resolves the local binary relative to the repo

## 0.1.0 (2026-12-30)

### Added
- egui GUI on top of aria2 JSON-RPC: queue, progress, speed, status
- Reliable controls: start, pause, resume, remove, retry (always via RPC)
- Scheduler: start/stop window in HH:MM, optional daily repeat, per-item
- Mandatory SHA-256 verification per download, with one automatic retry and
  quarantine of files that fail
- Automatic checksum discovery from GitHub Releases API digests and standard
  `SHA256SUMS` / `<file>.sha256` files
- Resume safety: remote size/ETag/Last-Modified captured and compared before
  resuming; changed remote discards the partial file
- Signed, hash-chained verification log (ed25519)
- Content dedupe: an existing local file with the same size and hash is reused
- Clipboard monitor for URLs
- Tray icon (StatusNotifier): hide-to-tray, show/hide, pause/resume all, quit
- Finish actions: notify, suspend, shutdown, or a custom command (env vars
  FETCHRQ_LAST_FILE/DIR/HASH), with a 30 s cancellable countdown
- Firefox connector extension: intercepts downloads over a size threshold,
  optional extension allowlist and unknown-size interception, page checksum
  detection, native-messaging host, signed builds
- CLI: `--add <url> [sha256] [--no-launch]`, `--resolve <url>`,
  `--selftest <url> [sha256]`, `--nmhost`, `--help`
- ETA estimate in the queue view
- Global download schedule (settings); pauses active downloads outside the window
- Duplicate-URL detection for the add box and browser/IPC adds
- Queue import/export (JSON)
- Typed download error reasons (checksum mismatch, remote changed, engine, other)
- systemd user unit (`packaging/fetchrq.service`), installed with `WITH_SYSTEMD=1`
- Platform support notes in the README (Linux-only)

### Changed
- Engine status is a typed `DownloadStatus` (aria2 JSON shape no longer leaks into the UI)
- Precheck/dedupe logic lives in `src/precheck.rs`; config/queue writes are atomic
- Checksum verification log rotates while keeping its hash chain
- Bounded reads for checksum bodies and IPC request lines
- Firefox connector: better page checksum detection (sum-file lines, BSD format,
  labelled hashes closest to the filename)

### CI / Dependencies
- CI: eslint + web-ext lint, cargo-deny (`deny.toml`), MSRV check; MSRV 1.96
- Bumped zbus (advisory fixes) and cookie 0.18.4 (RUSTSEC-2026-0594)
