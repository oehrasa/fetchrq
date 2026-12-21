#!/bin/sh
# Install fetchrq for the current user: binary on PATH, desktop entry, optional
# Firefox native-messaging host.
set -eu
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
BIN="${FETCHRQ_BIN:-$ROOT/target/release/fetchrq}"

if [ ! -x "$BIN" ]; then
  echo "Building release binary…"
  cargo build --release --manifest-path "$ROOT/Cargo.toml"
fi

mkdir -p "$HOME/.local/bin" "$HOME/.local/share/applications"
ln -sf "$BIN" "$HOME/.local/bin/fetchrq"
sed "s|^Exec=.*|Exec=fetchrq|" "$ROOT/fetchrq.desktop" > "$HOME/.local/share/applications/fetchrq.desktop"
update-desktop-database "$HOME/.local/share/applications" 2>/dev/null || true

if [ "${WITH_FIREFOX_HOST:-1}" = "1" ]; then
  "$ROOT/scripts/install-firefox-host.sh"
fi

echo "fetchrq installed: $HOME/.local/bin/fetchrq"
