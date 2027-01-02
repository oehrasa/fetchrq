#!/bin/sh
# Registers fetchrq as a Firefox native-messaging host for the fetchrq-connector
# extension (extension id: fetchrq-connector@oehrasa.github.io).
set -eu
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
FETCHRQ_BIN="${FETCHRQ_BIN:-$(command -v fetchrq || echo "$ROOT/target/release/fetchrq")}"
WRAPPER="$HOME/.local/bin/fetchrq-nmhost"
HOST_DIR="$HOME/.mozilla/native-messaging-hosts"

mkdir -p "$(dirname "$WRAPPER")" "$HOST_DIR"

cat > "$WRAPPER" <<EOF
#!/bin/sh
exec "$FETCHRQ_BIN" --nmhost
EOF
chmod +x "$WRAPPER"

cat > "$HOST_DIR/com.fetchrq.connector.json" <<EOF
{
  "name": "com.fetchrq.connector",
  "description": "fetchrq download connector",
  "path": "$WRAPPER",
  "type": "stdio",
  "allowed_extensions": ["fetchrq-connector@oehrasa.github.io"]
}
EOF

echo "Installed $HOST_DIR/com.fetchrq.connector.json"
echo "  host wrapper -> $WRAPPER"
echo "  fetchrq binary  -> $FETCHRQ_BIN"
