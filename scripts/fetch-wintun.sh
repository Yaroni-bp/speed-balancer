#!/usr/bin/env bash
# Fetches the signed Wintun 0.14.1 DLL (amd64) + licence into third_party/wintun/, verified by SHA256.
set -euo pipefail
cd "$(dirname "$0")/.."

readonly URL="https://www.wintun.net/builds/wintun-0.14.1.zip"
readonly SHA256="07c256185d6ee3652e09fa55c0b673e2624b565e02c4b9091c79ca7d2f24ef51"
readonly DEST="third_party/wintun"
readonly DLL="$DEST/bin/amd64/wintun.dll"

if [ -f "$DLL" ] && [ -f "$DEST/.verified-$SHA256" ]; then
  echo "wintun: cached $DLL"
  exit 0
fi

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
curl -fsSL --proto '=https' --tlsv1.2 -o "$tmp/wintun.zip" "$URL"
echo "$SHA256  $tmp/wintun.zip" | sha256sum -c --quiet -
unzip -q "$tmp/wintun.zip" 'wintun/bin/amd64/wintun.dll' 'wintun/LICENSE.txt' -d "$tmp"
mkdir -p "$DEST/bin/amd64"
cp "$tmp/wintun/bin/amd64/wintun.dll" "$DLL"
cp "$tmp/wintun/LICENSE.txt" "$DEST/LICENSE.txt"
rm -f "$DEST"/.verified-*
touch "$DEST/.verified-$SHA256"
echo "wintun: fetched and verified $DLL"
