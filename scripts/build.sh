#!/usr/bin/env bash
# build [probe|helper|app] — cross-builds Windows binaries in the toolchain container.
# Installers are copied to out/<mode>/ (bind mount) so they can be run on the Windows host.
set -euo pipefail
cd "$(dirname "$0")/.."
. scripts/lib.sh
. scripts/lib/bundle.sh

readonly REPO="$PWD"
readonly STAGED_EXT="$EXT_RESOURCE_DIR/chromium"
readonly STAGED_FIREFOX_EXT="$EXT_RESOURCE_DIR/firefox"

# Elevated/browser-launched sidecars may import only these system DLLs (SEC-T049 L2); compared case-insensitively.
# Taken from the build output; a new crate feature that needs another DLL must add it here on purpose.
readonly SB_HELPER_DLLS="kernel32 ws2_32 setupapi iphlpapi advapi32 shell32 ole32 ntdll
  api-ms-win-core-synch-l1-2-0 bcryptprimitives cfgmgr32"
readonly SB_NMHOST_DLLS="kernel32 api-ms-win-core-synch-l1-2-0 advapi32 shell32 combase ntdll"

# A clean Windows 10 may lack the VC++ runtime, and the WebView2 loader must be linked statically.
# Optional $2 = space-separated DLL allowlist (names without .dll); any other import fails the build.
assert_static_imports() {
  local exe="$1" allow="${2:-}" imports
  # Case-sensitive: import (and delay-import) entries print "DLL Name:", the export table's own name prints "DLL name:".
  imports="$(llvm-objdump -p "$exe" | grep -E '^[[:space:]]+DLL Name: ' || true)"
  echo "imports of $(basename "$exe"):"; echo "$imports"
  if grep -qiE 'vcruntime140|webview2loader' <<<"$imports"; then
    echo "FAIL: $exe imports VCRUNTIME140.dll or WebView2Loader.dll" >&2
    return 1
  fi
  [ -z "$allow" ] || assert_allowed_imports "$exe" "$allow" "$imports"
}

assert_allowed_imports() {
  local exe="$1" allow dll bad=0
  allow=" $(tr -s '[:space:]' ' ' <<<"${2,,}") "
  for dll in $(awk '{print $NF}' <<<"$3"); do
    [[ "$allow" == *" $(basename "${dll,,}" .dll) "* ]] && continue
    echo "FAIL: $(basename "$exe") imports $dll" >&2
    bad=1
  done
  return "$bad"
}

# aws-lc-sys exports its jitter-entropy entry points from every exe that links it (T081 decision a). The version
# prefix (aws_lc_<x_y_z>_) may change with a Cargo.lock bump; any other name fails the build.
readonly AWS_LC_EXPORTS="jent_entropy_collector_alloc jent_entropy_collector_free jent_entropy_init
  jent_entropy_init_ex jent_entropy_switch_notime_impl jent_read_entropy jent_read_entropy_safe
  jent_set_fips_failure_callback jent_version"

assert_known_exports() {
  local exe="$1" table name known bad=0
  table="$(llvm-readobj --coff-exports "$exe")" || return 1
  known=" $(tr -s '[:space:]' ' ' <<<"$AWS_LC_EXPORTS") "
  echo "exports of $(basename "$exe"):"
  while IFS= read -r name; do
    echo "  $name"
    [[ "$name" =~ ^aws_lc_[0-9]+(_[0-9]+)*_(.+)$ ]] && [[ "$known" == *" ${BASH_REMATCH[2]} "* ]] && continue
    echo "FAIL: $(basename "$exe") exports $name" >&2
    bad=1
  done < <(sed -n 's/^ *Name: //p' <<<"$table")
  return "$bad"
}

# Import rules (see assert_static_imports) plus the export allowlist, for the shipped exes.
verify_exe() {
  assert_static_imports "$@"
  assert_known_exports "$1"
}

# Copies the NSIS installer(s) from a release dir to out/<name>/.
publish_installer() {
  local release="$1" name="$2" exe
  rm -rf "out/$name"; mkdir -p "out/$name"
  cp "$release"/bundle/nsis/*-setup.exe "out/$name/"
  for exe in "out/$name"/*-setup.exe; do
    echo "installer: $exe ($(stat -c %s "$exe") bytes)"
  done
}

fail_unstaged() { echo "FAIL: $1 is not staged" >&2; return 1; }

# stage-bundle.sh leaves zero-byte sidecar placeholders and tauri-build skips an empty resource dir, so only this
# check stops an installer without the real host, extension or exact host manifests (SECURITY.md §3 T044).
assert_staged() {
  local exe staged
  for exe in $SIDECARS; do
    staged="$(staged_sidecar "$exe")"
    [ -s "$staged" ] || fail_unstaged "$staged"
  done
  [ -s "$STAGED_EXT/manifest.json" ] || fail_unstaged "$STAGED_EXT/manifest.json"
  # The Firefox build exists only once its source manifest does (T073); the host manifest is always staged.
  if [ -f extension/manifest.firefox.json ] && [ ! -s "$STAGED_FIREFOX_EXT/manifest.json" ]; then
    fail_unstaged "$STAGED_FIREFOX_EXT/manifest.json"
  fi
  node scripts/extension-manifests.mjs verify-host "$EXTENSION_ID_FILE" "$CHROMIUM_HOST_MANIFEST"
  node scripts/extension-manifests.mjs verify-host-firefox "$EXTENSION_ID_FILE" "$FIREFOX_HOST_MANIFEST"
}

# staticVCRuntime=false: tauri-build would force a dynamic UCRT, which clashes with +crt-static (.cargo/config.toml).
# Passed via --config (the CLI forwards it as TAURI_CONFIG); the STATIC_VCRUNTIME env var is deprecated.
readonly TAURI_CONFIG_PATCH='{"build":{"windows":{"staticVCRuntime":false}}}'

tauri_build() {
  local cargo_args=()
  "$REPO/scripts/seed-nsis-cache.sh"
  pnpm install --frozen-lockfile
  [ -f "$1/Cargo.lock" ] && cargo_args=(-- --locked)
  prep_win_target_dirs
  pnpm tauri build --runner cargo-xwin --target "$WIN_TARGET" --config "$TAURI_CONFIG_PATCH" \
    "${cargo_args[@]}"
}

build_probe() {
  local target_dir="${CARGO_TARGET_DIR:-$PWD/target}/hello-tauri"
  step "build probe (docker/hello-tauri)"
  (cd docker/hello-tauri && export CARGO_TARGET_DIR="$target_dir" && tauri_build src-tauri)
  assert_static_imports "$target_dir/$WIN_TARGET/release/hellotauri.exe"
  publish_installer "$target_dir/$WIN_TARGET/release" probe
}

# Builds one sidecar crate (<crate> → <exe>.exe), checks its imports against <allowlist> and its exports; the caller stages it.
build_sidecar() {
  local crate="$1" exe="$2" allow="$3"
  has_cargo && has_crate "$crate" || { skip "build-$crate" "no crates/$crate/Cargo.toml"; return; }
  step "build $crate"
  prep_win_target_dirs
  cargo xwin build -p "$crate" --release --target "$WIN_TARGET" --locked
  verify_exe "$RELEASE_DIR/$exe.exe" "$allow"
}

build_helper() {
  build_sidecar helper sb-helper "$SB_HELPER_DLLS"
  scripts/stage-bundle.sh
}

build_app() {
  if ! has_frontend || [ ! -f src-tauri/Cargo.toml ]; then
    skip build-app "needs src-tauri/Cargo.toml (T013) and package.json (T015)"; return
  fi
  build_sidecar helper sb-helper "$SB_HELPER_DLLS"
  build_sidecar nmhost sb-nmhost "$SB_NMHOST_DLLS"
  scripts/stage-bundle.sh
  scripts/build-extension.sh
  step "assert staged bundle files"
  assert_staged
  step "build app"
  tauri_build .
  verify_exe "$RELEASE_DIR/speedbalancer.exe"
  publish_installer "$RELEASE_DIR" app
}

case "${1:-app}" in
  probe) build_probe ;;
  helper) build_helper ;;
  app) build_app ;;
  *) echo "usage: scripts/build.sh [probe|helper|app]" >&2; exit 2 ;;
esac
