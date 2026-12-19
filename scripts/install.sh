#!/usr/bin/env bash
# Fetches Rust and frontend dependencies into the named volumes (runs in the toolchain container).
set -euo pipefail
cd "$(dirname "$0")/.."
. scripts/lib.sh

if has_cargo; then step "cargo fetch"; cargo fetch --locked; else skip cargo "no Cargo.toml"; fi
if has_frontend; then step "pnpm install"; pnpm install --frozen-lockfile; else skip pnpm "no package.json"; fi
