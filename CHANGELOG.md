# Changelog

## 0.1.0 (unreleased)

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

### Notes
- Internet speed tests are noisy; see BENCHMARK.md for the controlled result
  (all engines saturate a throttled link).
