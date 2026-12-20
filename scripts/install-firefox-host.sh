#!/bin/sh
# Registers qget as a Firefox native-messaging host for the qget-connector
# extension (extension id: qget@oehrasa.local).
set -eu
QGET_BIN="${QGET_BIN:-$(command -v qget || echo "$HOME/Projects/qget/target/release/qget")}"
WRAPPER="$HOME/.local/bin/qget-nmhost"
HOST_DIR="$HOME/.mozilla/native-messaging-hosts"

mkdir -p "$(dirname "$WRAPPER")" "$HOST_DIR"

cat > "$WRAPPER" <<EOF
#!/bin/sh
exec "$QGET_BIN" --nmhost
EOF
chmod +x "$WRAPPER"

cat > "$HOST_DIR/com.qget.connector.json" <<EOF
{
  "name": "com.qget.connector",
  "description": "qget download connector",
  "path": "$WRAPPER",
  "type": "stdio",
  "allowed_extensions": ["qget@oehrasa.local"]
}
EOF

echo "Installed $HOST_DIR/com.qget.connector.json"
echo "  host wrapper -> $WRAPPER"
echo "  qget binary  -> $QGET_BIN"
