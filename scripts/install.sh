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

mkdir -p "$HOME/.local/bin" "$HOME/.local/share/applications" \
  "$HOME/.local/share/icons/hicolor/128x128/apps"
ln -sf "$BIN" "$HOME/.local/bin/fetchrq"
sed "s|^Exec=.*|Exec=fetchrq|" "$ROOT/fetchrq.desktop" > "$HOME/.local/share/applications/fetchrq.desktop"
install -m644 "$ROOT/firefox-extension/icons/icon-128.png" \
  "$HOME/.local/share/icons/hicolor/128x128/apps/fetchrq.png"
update-desktop-database "$HOME/.local/share/applications" 2>/dev/null || true

if [ "${WITH_FIREFOX_HOST:-1}" = "1" ]; then
  "$ROOT/scripts/install-firefox-host.sh"
fi

if [ "${WITH_SYSTEMD:-0}" = "1" ]; then
  mkdir -p "$HOME/.config/systemd/user"
  cp "$ROOT/packaging/fetchrq.service" "$HOME/.config/systemd/user/fetchrq.service"
  systemctl --user daemon-reload 2>/dev/null || true
  systemctl --user enable --now fetchrq.service 2>/dev/null || true
  echo "systemd user unit installed: fetchrq.service"
fi

echo "fetchrq installed: $HOME/.local/bin/fetchrq"
