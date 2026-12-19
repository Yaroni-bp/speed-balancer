#!/usr/bin/env bash
# build-extension [host] — host manifests + unpacked MV3 extension builds from extension/ (ARCHITECTURE §15.7, §16.7),
# in the toolchain container. Output: src-tauri/resources/{nmhost,extension/{chromium,firefox}}/ for the installer,
# mirrored to out/extension/{chromium,firefox}/. `host` writes only the host manifests (stage-bundle.sh: tauri-build
# needs the files for `check`). The Firefox build is skipped while extension/manifest.firefox.json is absent (T073).
set -euo pipefail
cd "$(dirname "$0")/.."
. scripts/lib.sh
. scripts/lib/bundle.sh

# Override only for tests of the null-value failure; the contract file is the single source.
readonly ID_FILE="${SB_EXTENSION_ID_FILE:-$EXTENSION_ID_FILE}"
readonly COPY_DIR="out/extension"
readonly DIST="extension/dist"
readonly FIREFOX_SOURCE="extension/manifest.firefox.json"

host_manifest() {
  step "host manifests"
  mkdir -p "$HOST_MANIFEST_DIR"
  node scripts/extension-manifests.mjs host "$ID_FILE" "$CHROMIUM_HOST_MANIFEST"
  node scripts/extension-manifests.mjs host-firefox "$ID_FILE" "$FIREFOX_HOST_MANIFEST"
}

# tsc decides the layout under dist/ (rootDir widens to the repo when the extension imports contracts/).
compile() {
  local src_out="$DIST"
  step "tsc -p extension"
  rm -rf "$DIST"
  # --noEmitOnError: a rootDir error otherwise emits JS next to the sources (seen with contracts/*.ts).
  pnpm tsc -p extension/tsconfig.json --noEmit false --noEmitOnError --outDir "$DIST"
  [ -d "$DIST/extension/src" ] && src_out="$DIST/extension/src"
  # Non-TS files under src/ (popup HTML/CSS) land next to their compiled JS.
  (cd extension/src && find . -type f ! -name '*.ts' -exec cp --parents {} "$OLDPWD/$src_out/" \;)
}

# assemble <browser> <extension-manifests mode> <source manifest>: same dist, locales, icons, tokens and fonts for
# every browser; only manifest.json differs.
assemble() {
  local out="$EXT_RESOURCE_DIR/$1" copy="$COPY_DIR/$1"
  step "assemble $out"
  rm -rf "$out"
  mkdir -p "$out/fonts"
  cp -R "$DIST/." "$out/"
  node scripts/extension-manifests.mjs "$2" "$ID_FILE" "$3" "$out/manifest.json"
  cp -R extension/_locales extension/icons "$out/"
  cp design/tokens.css "$out/tokens.css"
  cp design/board/fonts/inter-*.woff2 "$out/fonts/"
  rm -rf "$copy"
  mkdir -p "$COPY_DIR"
  cp -R "$out" "$copy"
  echo "extension: $copy"
}

# Without the source manifest the resource dir stays empty (tauri-build skips it) and no stale build is bundled.
assemble_firefox() {
  if [ -f "$FIREFOX_SOURCE" ]; then
    assemble firefox ext-firefox "$FIREFOX_SOURCE"
  else
    rm -rf "${EXT_RESOURCE_DIR:?}/firefox" "$COPY_DIR/firefox"
    mkdir -p "$EXT_RESOURCE_DIR/firefox"
    skip build-extension-firefox "no $FIREFOX_SOURCE (T073)"
  fi
}

host_manifest
[ "${1:-}" = host ] && exit 0
[ -f extension/tsconfig.json ] || { skip build-extension "no extension/tsconfig.json (T041)"; exit 0; }
compile
assemble chromium ext extension/manifest.chromium.json
assemble_firefox
