#!/usr/bin/env bash
# Pre-seeds the Tauri NSIS plugin cache with curl: the bundler's own downloader fails on this
# GitHub asset (TLS close_notify EOF). SHA256 pinned; the file also matches the SHA1 the tauri CLI 2.12.6 expects.
set -euo pipefail

readonly URL="https://github.com/tauri-apps/nsis-tauri-utils/releases/download/nsis_tauri_utils-v0.5.3/nsis_tauri_utils.dll"
readonly SHA256="5ba143b5db4a87d32d6e7802e033330aae56cbceabe0d1e3ba41948385ad4709"
readonly DEST="${XDG_CACHE_HOME:-$HOME/.cache}/tauri/NSIS/Plugins/x86-unicode/additional/nsis_tauri_utils.dll"

if [ -f "$DEST" ] && echo "$SHA256  $DEST" | sha256sum -c --quiet - 2>/dev/null; then
  echo "nsis cache: cached $DEST"
  exit 0
fi
tmp="$(mktemp)"
trap 'rm -f "$tmp"' EXIT
curl -fsSL --proto '=https' --tlsv1.2 --retry 3 -o "$tmp" "$URL"
echo "$SHA256  $tmp" | sha256sum -c --quiet -
mkdir -p "$(dirname "$DEST")"
mv "$tmp" "$DEST"
echo "nsis cache: fetched and verified $DEST"
