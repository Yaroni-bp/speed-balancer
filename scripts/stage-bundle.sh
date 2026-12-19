#!/usr/bin/env bash
# Makes every bundle path tauri-build checks exist: wintun.dll, the helper and nmhost sidecars (real if built, else
# placeholder), both host manifests and the extension resource dirs (filled by build-extension.sh; empty is skipped).
set -euo pipefail
cd "$(dirname "$0")/.."
. scripts/lib.sh
. scripts/lib/bundle.sh

# Copies <name>.exe from the release dir to its staged sidecar path, or leaves an empty placeholder.
stage_sidecar() {
  local built="$RELEASE_DIR/$1.exe" staged
  staged="$(staged_sidecar "$1")"
  if [ -f "$built" ]; then
    cp "$built" "$staged"
    echo "stage: $1 $built -> $staged"
  elif [ ! -f "$staged" ]; then
    : > "$staged"
    echo "stage: placeholder $staged ($1 not built yet)"
  fi
}

scripts/fetch-wintun.sh
mkdir -p "$SIDECAR_DIR" "$EXT_RESOURCE_DIR/chromium" "$EXT_RESOURCE_DIR/firefox"
scripts/build-extension.sh host
for sidecar in $SIDECARS; do stage_sidecar "$sidecar"; done
