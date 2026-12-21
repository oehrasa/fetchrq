#!/bin/sh
# Removes the fetchrq Firefox native-messaging host registration.
set -eu
rm -f "$HOME/.mozilla/native-messaging-hosts/com.fetchrq.connector.json"
rm -f "$HOME/.local/bin/fetchrq-nmhost"
echo "Removed the fetchrq native messaging host (the extension itself is removed in about:addons)."
