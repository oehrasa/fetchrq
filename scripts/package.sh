#!/usr/bin/env bash
# Build distributable fetchrq packages into dist/:
#   fetchrq_<version>_amd64.deb
#   fetchrq-<version>-x86_64.AppImage
#   fetchrq-<version>-x86_64.tar.gz
#   SHA256SUMS
#
# Usage: scripts/package.sh [--skip-build] [output-dir]
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
SKIP_BUILD=0
OUT_DIR="$ROOT/dist"
if [ "${1:-}" = "--skip-build" ]; then
  SKIP_BUILD=1
  shift
fi
if [ -n "${1:-}" ]; then
  OUT_DIR="$1"
fi

VERSION="$(awk '
  /^\[package\]/ { in_pkg = 1; next }
  /^\[/ { in_pkg = 0 }
  in_pkg && /^version *=/ { gsub(/"/, "", $3); print $3; exit }
' "$ROOT/Cargo.toml")"
[ -n "$VERSION" ] || { echo "error: could not read version from Cargo.toml" >&2; exit 1; }

ARCH="x86_64"
DEB_ARCH="amd64"
ICON="$ROOT/firefox-extension/icons/icon-128.png"
DESKTOP="$ROOT/fetchrq.desktop"
SERVICE="$ROOT/packaging/fetchrq.service"

if [ "$SKIP_BUILD" -eq 0 ]; then
  cargo build --release --locked --manifest-path "$ROOT/Cargo.toml"
fi
BIN="${FETCHRQ_BIN:-$ROOT/target/release/fetchrq}"
[ -x "$BIN" ] || { echo "error: release binary not found at $BIN" >&2; exit 1; }

mkdir -p "$OUT_DIR"
OUT_DIR="$(cd "$OUT_DIR" && pwd)"
STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT

# System-wide systemd unit (the source unit points at ~/.local/bin for dev installs).
system_unit() {
  sed 's|%h/.local/bin/fetchrq|/usr/bin/fetchrq|g' "$SERVICE"
}

nmhost_manifest() {
  cat <<'EOF'
{
  "name": "com.fetchrq.connector",
  "description": "fetchrq download connector",
  "path": "/usr/bin/fetchrq-nmhost",
  "type": "stdio",
  "allowed_extensions": ["fetchrq-connector@oehrasa.github.io"]
}
EOF
}

nmhost_wrapper() {
  cat <<'EOF'
#!/bin/sh
exec /usr/bin/fetchrq --nmhost
EOF
}

# --- tarball ---------------------------------------------------------------
TAR_DIR="$STAGE/fetchrq-$VERSION-$ARCH"
install -Dm755 "$BIN" "$TAR_DIR/fetchrq"
install -Dm644 "$DESKTOP" "$TAR_DIR/fetchrq.desktop"
install -Dm644 "$ICON" "$TAR_DIR/fetchrq.png"
system_unit > "$TAR_DIR/fetchrq.service"
install -Dm644 "$ROOT/README.md" "$TAR_DIR/README.md"
install -Dm644 "$ROOT/CHANGELOG.md" "$TAR_DIR/CHANGELOG.md"
install -Dm644 "$ROOT/LICENSE" "$TAR_DIR/LICENSE"
tar -C "$STAGE" -czf "$OUT_DIR/fetchrq-$VERSION-$ARCH.tar.gz" "fetchrq-$VERSION-$ARCH"

# --- .deb ------------------------------------------------------------------
DEB_DIR="$STAGE/deb"
install -Dm755 "$BIN" "$DEB_DIR/usr/bin/fetchrq"
nmhost_wrapper > "$STAGE/fetchrq-nmhost"
install -Dm755 "$STAGE/fetchrq-nmhost" "$DEB_DIR/usr/bin/fetchrq-nmhost"
install -Dm644 "$DESKTOP" "$DEB_DIR/usr/share/applications/fetchrq.desktop"
install -Dm644 "$ICON" "$DEB_DIR/usr/share/icons/hicolor/128x128/apps/fetchrq.png"
system_unit > "$STAGE/fetchrq.service"
install -Dm644 "$STAGE/fetchrq.service" "$DEB_DIR/usr/lib/systemd/user/fetchrq.service"
nmhost_manifest > "$STAGE/com.fetchrq.connector.json"
install -Dm644 "$STAGE/com.fetchrq.connector.json" \
  "$DEB_DIR/usr/lib/mozilla/native-messaging-hosts/com.fetchrq.connector.json"
install -Dm644 "$ROOT/README.md" "$DEB_DIR/usr/share/doc/fetchrq/README.md"
install -Dm644 "$ROOT/CHANGELOG.md" "$DEB_DIR/usr/share/doc/fetchrq/CHANGELOG.md"
cat > "$STAGE/copyright" <<'EOF'
Format: https://www.debian.org/doc/packaging-manuals/copyright-format/1.0/
Upstream-Name: fetchrq
Source: https://github.com/oehrasa/fetchrq

Files: *
Copyright: 2026 oehrasa
License: GPL-3.0-or-later
 On Debian systems the full text of the GNU General Public License version 3
 can be found in /usr/share/common-licenses/GPL-3.
EOF
install -Dm644 "$STAGE/copyright" "$DEB_DIR/usr/share/doc/fetchrq/copyright"

INSTALLED_SIZE="$(du -sk "$DEB_DIR" | cut -f1)"
mkdir -p "$DEB_DIR/DEBIAN"
cat > "$STAGE/control" <<EOF
Package: fetchrq
Version: $VERSION
Section: net
Priority: optional
Architecture: $DEB_ARCH
Maintainer: oehrasa <oehrysy32@gmail.com>
Installed-Size: $INSTALLED_SIZE
Depends: aria2, libc6 (>= 2.35), libx11-6, libx11-xcb1, libxcb1, libxcursor1, libxi6, libxkbcommon0, libxkbcommon-x11-0, libwayland-client0, libwayland-egl1, libegl1, libgl1, libfontconfig1, xdg-utils
Recommends: zenity, systemd
Description: download manager with reliable scheduler and SHA-256 verification
 fetchrq is a small Linux desktop download manager built on top of aria2 via
 JSON-RPC. Every download carries an expected SHA-256 and only counts as
 complete when the hash matches; interrupted downloads are resumed only after
 checking the remote size, ETag and Last-Modified.
EOF
install -Dm644 "$STAGE/control" "$DEB_DIR/DEBIAN/control"
dpkg-deb --build --root-owner-group "$DEB_DIR" \
  "$OUT_DIR/fetchrq_${VERSION}_${DEB_ARCH}.deb" >/dev/null

# --- AppImage --------------------------------------------------------------
APPDIR="$STAGE/AppDir"
mkdir -p "$APPDIR"
install -Dm755 "$BIN" "$APPDIR/usr/bin/fetchrq"

# Bundle aria2c and its shared libraries so the AppImage works without a
# system aria2 install. glibc and the dynamic loader are left to the host.
bundle_aria2() {
  local src="$1"
  install -Dm755 "$src" "$APPDIR/usr/bin/aria2c"
  local lib base
  while IFS= read -r lib; do
    [ -f "$lib" ] || continue
    base="$(basename "$lib")"
    case "$base" in
      libc.so.*|libm.so.*|libdl.so.*|libpthread.so.*|librt.so.*|libresolv.so.*|\
      libutil.so.*|libnsl.so.*|libanl.so.*|ld-linux*.so.*|linux-vdso.so.*)
        continue ;;
    esac
    install -Dm644 "$lib" "$APPDIR/usr/lib/$base"
  done < <(ldd "$src" | awk '{print $3}' | grep '^/')
}

if ARIA2C="$(command -v aria2c 2>/dev/null)"; then
  bundle_aria2 "$ARIA2C"
else
  echo "warning: aria2c not found; the AppImage will require system aria2" >&2
fi

install -Dm644 "$DESKTOP" "$APPDIR/fetchrq.desktop"
install -Dm644 "$DESKTOP" "$APPDIR/usr/share/applications/fetchrq.desktop"
install -Dm644 "$ICON" "$APPDIR/fetchrq.png"
install -Dm644 "$ICON" "$APPDIR/usr/share/icons/hicolor/128x128/apps/fetchrq.png"
system_unit > "$STAGE/fetchrq.service"
install -Dm644 "$STAGE/fetchrq.service" "$APPDIR/usr/lib/systemd/user/fetchrq.service"
cat > "$APPDIR/AppRun" <<'EOF'
#!/bin/sh
HERE="$(dirname "$(readlink -f "$0")")"
export PATH="$HERE/usr/bin:$PATH"
export LD_LIBRARY_PATH="$HERE/usr/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
exec "$HERE/usr/bin/fetchrq" "$@"
EOF
chmod 755 "$APPDIR/AppRun"

if [ -z "${APPIMAGETOOL:-}" ]; then
  APPIMAGETOOL="$STAGE/appimagetool-$ARCH.AppImage"
  curl -fsSL -o "$APPIMAGETOOL" \
    "https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-$ARCH.AppImage"
  chmod +x "$APPIMAGETOOL"
fi
ARCH="$ARCH" APPIMAGE_EXTRACT_AND_RUN=1 "$APPIMAGETOOL" --no-appstream \
  "$APPDIR" "$OUT_DIR/fetchrq-$VERSION-$ARCH.AppImage"

# --- checksums -------------------------------------------------------------
(
  cd "$OUT_DIR"
  sha256sum \
    "fetchrq_${VERSION}_${DEB_ARCH}.deb" \
    "fetchrq-$VERSION-$ARCH.AppImage" \
    "fetchrq-$VERSION-$ARCH.tar.gz" > SHA256SUMS
)

echo "Built packages in $OUT_DIR:"
ls -lh "$OUT_DIR"
