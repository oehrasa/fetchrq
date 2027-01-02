# fetchrq

[![CI](https://github.com/oehrasa/fetchrq/actions/workflows/ci.yml/badge.svg)](https://github.com/oehrasa/fetchrq/actions/workflows/ci.yml)
[![License: GPL-3.0](https://img.shields.io/badge/License-GPL--3.0-blue.svg)](LICENSE)

**A small Linux download manager with a reliable scheduler and mandatory SHA-256
verification**, built in Rust (egui) on top of [aria2](https://aria2.github.io/) via JSON-RPC.

![fetchrq screenshot](docs/screenshot.png)

## Why

Most download managers trust a partial transfer: interrupt and resume a
multi-segment download and it may still call the file "complete" even when a
segment is corrupt (right size, wrong bytes). fetchrq was written after exactly
that happened with several ISOs:

- **Verification is not optional.** Every download carries an expected
  SHA-256 (given, discovered, or explicitly marked unverified), and
  `complete` means the hash matched.
- **Resume safety.** Remote size/ETag/Last-Modified are captured and compared
  before resuming; a changed remote file discards the partial data.
- **Control always works.** Start/pause/remove go through aria2's RPC; no
  stuck "scheduled but unstoppable" queue.

## Features

- Queue with live state, progress, speed, and a status bar summary
- Start / Pause / Resume / Remove / Retry, individually or all at once
- Scheduler: start/stop window (`HH:MM`, optional daily repeat), per item,
  with a 24-hour window visualisation
- Speed limit, connections, split, retry policy
- SHA-256 verification on completion, one automatic retry from scratch, and
  quarantine of files that fail
- Automatic checksum discovery: GitHub Releases API digest, `SHA256SUMS`,
  `<file>.sha256` (no HTML scraping)
- Signed verification log (ed25519, hash-chained) of everything verified
- Content dedupe: skip the download when the same size+SHA-256 is already local
- Clipboard monitor, per-item notifications, finish actions (notify / suspend /
  shutdown / custom command with `FETCHRQ_LAST_*` env vars)
- Tray icon (StatusNotifier): close to tray, show/hide, pause/resume all, quit
- Firefox connector extension: intercept downloads above a size threshold,
  extension allowlist, unknown-size option, page checksum detection
- CLI: `--add`, `--resolve`, `--selftest`, `--nmhost`

## Install (user)

### Packaged builds

Each `v*` tag publishes a GitHub Release (built by `.github/workflows/release.yml`):

- `fetchrq_<version>_amd64.deb` — Debian/Ubuntu package (`sudo apt install ./fetchrq_<version>_amd64.deb`);
  installs the binary, desktop entry, icon, systemd user unit and Firefox native-messaging host
- `fetchrq-<version>-x86_64.AppImage` — portable bundle (`chmod +x` and run; includes `aria2c`;
  needs FUSE 2, or run with `--appimage-extract-and-run` if FUSE is unavailable)
- `fetchrq-<version>-x86_64.tar.gz` — standalone binary, desktop entry, icon, systemd unit and docs
- `SHA256SUMS` — checksums for the files above

The `.deb` requires `aria2` (pulled in as a dependency); the tarball needs `aria2` installed.

### From source

```bash
./scripts/install.sh          # builds, installs ~/.local/bin/fetchrq + desktop entry + icon
```

The Firefox connector is optional:

```bash
./scripts/install-firefox-host.sh
# then install the signed XPI from the GitHub Release (or addons.mozilla.org once listed)
# via about:addons → ⚙ → Install Add-on From File
```

For development, an unsigned work-in-progress build can be packed with
`cd firefox-extension && npx web-ext build`.

### Autostart with systemd (optional)

A user unit is included at `packaging/fetchrq.service` (`PartOf=graphical-session.target`,
so it starts with the graphical session). Install it with:

```bash
WITH_SYSTEMD=1 ./scripts/install.sh
# or manually:
cp packaging/fetchrq.service ~/.config/systemd/user/fetchrq.service
systemctl --user daemon-reload
systemctl --user enable --now fetchrq.service
```

`systemctl --user status fetchrq` / `journalctl --user -u fetchrq` show its state and logs.

## Usage

```bash
fetchrq                              # GUI
fetchrq --add <url> [sha256]          # hand a download to the running instance
fetchrq --add <url> --no-launch       # …never start the GUI if it's not running
fetchrq --resolve <url>              # discover a published checksum
fetchrq --selftest <url> [sha256]     # headless engine test
fetchrq --help
```

## Configuration

| Path | Contents |
| --- | --- |
| `~/.config/fetchrq/config.json` | settings |
| `~/.config/fetchrq/queue.json` | download queue |
| `~/.config/fetchrq/aria2.session` | aria2 resume session |
| `~/.config/fetchrq/verification.log.jsonl` | signed verification log |
| `~/.config/fetchrq/signing.key` | ed25519 key for the log (0600) |

`FETCHRQ_TIMING=1 fetchrq` prints startup timings (eframe init, tray, aria2 RPC).

## Architecture

```
src/
├── main.rs      CLI modes (--add/--resolve/--selftest/--nmhost) and the GUI entry
├── app.rs       egui app: queue UI, scheduler, polling, checksum results, hooks
├── aria2.rs     aria2c child process + JSON-RPC client
├── engine.rs    EngineControl/EngineStatus/DownloadEngine traits (+ MockEngine)
├── services.rs  ChecksumSource/VerificationLog/Notifier traits and impls
├── checksum.rs  checksum discovery (release APIs, sum files). Injectable fetcher
├── ipc.rs       unix-socket API for the browser connector
├── model.rs     QueueItem/Settings, persistence, helpers (window, tail, rotate)
├── tray.rs      StatusNotifier tray icon (ksni)
└── vlog.rs      signed, hash-chained verification log
├── precheck.rs  off-UI-thread HEAD validation + content-addressed dedupe
├── perf.rs      ignored perf benches + a linear-time regression guard
firefox-extension/  WebExtension connector + Node tests
```

The UI depends on traits, not on aria2 directly, so the engine can be replaced
and services can be mocked in tests.

## Development

```bash
cargo build --release
cargo fmt && cargo clippy -- -D warnings && cargo test
cd firefox-extension && node --test test/checksum-utils.test.js
# opt-in live checksum tests (network):
cargo test -- --ignored
```

Performance probes and the required benchmark methodology are documented in
[`docs/BENCHMARKS.md`](docs/BENCHMARKS.md).

### Packaging a release

```bash
./scripts/package.sh                # builds release binary, .deb, AppImage, .tar.gz, SHA256SUMS into dist/
./scripts/package.sh --skip-build   # reuse target/release/fetchrq
```

Pushing a tag that matches the `Cargo.toml` version (e.g. `v0.1.0`) triggers the
Release workflow, which builds the same packages and attaches them to a GitHub
Release. `workflow_dispatch` builds the artifacts without publishing a release.

## Platform support

fetchrq targets **Linux desktop** today. The following are Linux-only and would
need a platform layer to run elsewhere:

| Area | Linux-only code |
| --- | --- |
| Tray icon | StatusNotifier via `ksni` |
| Install / autostart | `fetchrq.desktop`, systemd user unit, `xdotool`/`zenity` dialogs |
| Open file / folder | `xdg-open` |
| Finish actions | `systemctl suspend` / `systemctl poweroff` |
| IPC | Unix-domain socket (`UnixStream`), `XDG_RUNTIME_DIR` |
| Signing key | `/dev/urandom` |
| Config dir | `~/.config/fetchrq` |

macOS and Windows are not supported and untested; a portable build would need
per-platform equivalents for the rows above (e.g. a tray abstraction, a native
file-picker, `open`/`start`, and a named-pipe or TCP IPC for the connector).
The extension itself is Firefox-only (no Chrome/Chromium manifest).

## Known limitations

- HTTP/HTTPS/FTP only (no torrents)
- The scheduler runs only while fetchrq is open
- Engine settings (connections, split) apply to new downloads unless the engine is restarted
- Firefox connector needs a signed XPI for a permanent install

## License

GPL-3.0-or-later. See [LICENSE](LICENSE).
