# AMO listing (draft)

Submit at <https://addons.mozilla.org/developers/> → *Submit a New Add-on* →
"On this site" (listed), upload `web-ext build` output or the signed XPI.

## Metadata

- **Name:** fetchrq connector
- **Extension ID:** `fetchrq-connector@oehrasa.github.io`
- **Summary:** Hands large Firefox downloads to the local fetchrq download manager, with SHA-256 detection.
- **License:** GPL-3.0-or-later
- **Category:** Download Management
- **Homepage / support:** https://github.com/oehrasa/fetchrq
- **Icon:** `icons/icon-128.png`

## Description

fetchrq connector intercepts Firefox downloads above a size you choose and
hands them to the fetchrq desktop app running on your machine, so large files
(ISOs, archives, installers) are downloaded by a manager that can pause,
resume safely and verify a SHA-256 checksum.

- Configurable minimum size, extension allowlist, and optional interception
  when the size is unknown.
- Offers published checksums found on the page you downloaded from, or in
  standard `SHA256SUMS` / `<file>.sha256` files.
- Everything is local: the extension talks to the fetchrq native host over
  native messaging; no data is sent to any server.

Requires the fetchrq app and its native host:
https://github.com/oehrasa/fetchrq (see "Firefox connector" in the README).

## Permissions justification (for reviewers)

- `downloads` - to detect a new download, ask fetchrq for its size, cancel it
  in Firefox and re-queue it in fetchrq.
- `nativeMessaging` - to send the download's URL/filename to the
  user-installed native host `com.fetchrq.connector` on the same machine.
- `storage` - to keep the user's options (minimum size, allowlist, toggle).
- optional `*://*/*` - requested from the popup, used only to read the page
  that offered a download to look for a published checksum. Nothing is sent
  off the machine.

## Pre-submission checklist

- [ ] Public GitHub repo with README/install instructions
- [ ] Icon rights confirmed (artwork owned/licensed by the author)
- [ ] `web-ext lint`: 0 errors
- [x] Version bumped (0.3.4)
- [ ] Screenshots of the popup/options (AMO listing)
- [ ] Privacy: no data collection; native messaging is local
