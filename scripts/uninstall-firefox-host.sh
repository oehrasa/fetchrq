#!/bin/sh
# Removes the qget Firefox native-messaging host registration.
set -eu
rm -f "$HOME/.mozilla/native-messaging-hosts/com.qget.connector.json"
rm -f "$HOME/.local/bin/qget-nmhost"
echo "Removed the qget native messaging host (the extension itself is removed in about:addons)."
