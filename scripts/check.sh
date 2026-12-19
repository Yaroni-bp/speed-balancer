#!/usr/bin/env bash
# check = format + lint (complexity limits in clippy.toml / biome.json) + typecheck, for Linux and the Windows target.
# Runs in the toolchain container; each step prints SKIP while its manifest does not exist yet.
set -euo pipefail
cd "$(dirname "$0")/.."
. scripts/lib.sh
. scripts/lib/store-loader.sh

rust_fmt() {
  has_cargo || { skip fmt "no Cargo.toml"; return; }
  step "cargo fmt"; cargo fmt --all --check
}

clippy_linux() {
  local pkgs=() crate
  for crate in sb-core sb-engine; do
    if has_cargo && has_crate "$crate"; then pkgs+=(-p "$crate"); else skip "clippy-$crate" "no crates/$crate/Cargo.toml"; fi
  done
  [ ${#pkgs[@]} -gt 0 ] || return 0
  step "cargo clippy (linux)"; cargo clippy "${pkgs[@]}" --all-targets -- -D warnings
  has_crate sb-engine || return 0
  # Second pass: testkit-only code and the integration tests that need it (the first pass lints without it).
  step "cargo clippy -p sb-engine --features testkit"
  cargo clippy -p sb-engine --features testkit --all-targets -- -D warnings
}

# tauri generate_context! needs dist/; without a frontend a placeholder page stands in.
frontend_build() {
  if has_frontend; then
    step "pnpm build"; pnpm install --frozen-lockfile; pnpm build; return
  fi
  skip frontend-build "no package.json"
  [ -f dist/index.html ] || { mkdir -p dist; echo '<!doctype html><title>placeholder</title>' > dist/index.html; }
}

clippy_windows() {
  has_cargo || { skip clippy-windows "no Cargo.toml"; return; }
  scripts/stage-bundle.sh
  prep_win_target_dirs
  step "cargo xwin clippy ($WIN_TARGET)"
  cargo xwin clippy --workspace --target "$WIN_TARGET" -- -D warnings
}

frontend_lint() {
  has_frontend || { skip biome "no package.json"; skip tsc "no package.json"; return; }
  step "biome ci"; pnpm biome ci .
  step "tsc"; pnpm tsc --noEmit
}

# The root tsconfig covers only src/; the extension has its own (chrome types, no DOM-app paths).
extension_lint() {
  [ -f extension/tsconfig.json ] || { skip extension "no extension/tsconfig.json"; return; }
  # Fails while biome.json files.includes lacks extension/**: unlinted extension code must not pass silently.
  step "biome ci extension"
  pnpm biome ci extension || { echo "FAIL: biome checked nothing or found issues in extension/ (files.includes?)" >&2; return 1; }
  step "tsc -p extension"; pnpm tsc -p extension/tsconfig.json --noEmit
}

rust_fmt
store_loader_rule
clippy_linux
frontend_build
clippy_windows
frontend_lint
extension_lint
echo "check: OK"
