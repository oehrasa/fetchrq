# qget

A small, native Linux download manager with a **reliable scheduler** and **reliable stop/remove controls**, built in Rust (egui) on top of [aria2](https://aria2.github.io/) via JSON-RPC.

Made to replace Persepolis's flaky scheduled downloads: pausing and removing always act immediately, and every finished file can be verified against an expected SHA-256.

## Features

- Add many HTTP/HTTPS/FTP URLs at once, per-item destination folder
- Live queue: state, progress, speed
- Controls via aria2 RPC: **Start, Pause, Resume, Remove, Retry**
- **Scheduler**: start at HH:MM, optional stop at HH:MM, optional daily repeat
- Settings: connections, split, **speed limit**, **retry policy**
- **SHA-256 verification** on completion, with `checksum-failed` badge and one-click retry
- **Automatic checksum discovery** when you add a URL without a hash: GitHub Releases API digest, or standard `SHA256SUMS` / `<filename>.sha256` files next to the file
- **Signed verification log**: every verified download is appended (ed25519-signed, hash-chained) to `~/.config/qget/verification.log.jsonl`; tampering breaks verification
- **Quarantine**: a file that fails verification is kept in `~/.config/qget/quarantine/`, never silently deleted
- **Clipboard monitor**: URL copied elsewhere is offered for adding
- **Finish action** when the queue drains: notify (default), suspend, or shutdown (30 s cancellable countdown)
- **Tray icon** (StatusNotifier): closing the window keeps qget running; menu has Show/Hide, Pause all, Resume all, Quit
- Queue and settings persist in `~/.config/qget/`

## Requirements

- `aria2` (the app starts and owns its own `aria2c` RPC instance on `127.0.0.1:6800`)
- A desktop session (X11 or Wayland) for the GUI

## Build & run

```bash
cargo build --release
./target/release/qget
```

## Firefox connector (optional)

`firefox-extension/` holds the **qget connector** extension (id `qget@oehrasa.local`):
Firefox downloads above a configurable size are cancelled and handed to qget,
which also tries to discover the published checksum.

```bash
./scripts/install-firefox-host.sh     # registers the native-messaging host
```

Then load `firefox-extension/` in Firefox via `about:debugging` (temporary) or
sign it unlisted on addons.mozilla.org.

## Headless self-test

Starts aria2, downloads a URL, waits for completion and optionally verifies a SHA-256:

```bash
./target/release/qget --selftest http://127.0.0.1:8000/test.bin [expected-sha256]
```

## Config

| Path | Contents |
|---|---|
| `~/.config/qget/config.json` | settings |
| `~/.config/qget/queue.json` | download queue |
| `~/.config/qget/aria2.session` | aria2 resume session |

Startup timing can be inspected with `QGET_TIMING=1 qget` (prints eframe init,
tray and aria2 RPC timings to stderr).

## Known limitations

- No torrents/magnets (HTTP/FTP only)
- The scheduler runs only while qget is open
- aria2 engine options (connections, split) apply to new downloads

## Performance

See [BENCHMARK.md](BENCHMARK.md) for engine, real-network and GUI-memory comparisons.

## Roadmap

- Per-item speed limits / proxy
- Export/import queue
- Torrent support

## License

TBD.
