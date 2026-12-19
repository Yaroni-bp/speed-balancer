# Installer bundle paths shared by build.sh, build-extension.sh and stage-bundle.sh (sourced after scripts/lib.sh).
readonly RELEASE_DIR="${CARGO_TARGET_DIR:-target}/$WIN_TARGET/release"
readonly SIDECAR_DIR="src-tauri/binaries"
readonly SIDECARS="sb-helper sb-nmhost"
readonly EXTENSION_ID_FILE="contracts/extension-id.json"
readonly HOST_MANIFEST_DIR="src-tauri/resources/nmhost"
readonly CHROMIUM_HOST_MANIFEST="$HOST_MANIFEST_DIR/com.speedbalancer.host.chromium.json"
readonly FIREFOX_HOST_MANIFEST="$HOST_MANIFEST_DIR/com.speedbalancer.host.firefox.json"
readonly EXT_RESOURCE_DIR="src-tauri/resources/extension"

# tauri-build looks for externalBin sidecars as <name>-<triple>.exe.
staged_sidecar() { echo "$SIDECAR_DIR/$1-$WIN_TARGET.exe"; }
