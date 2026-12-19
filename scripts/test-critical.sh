#!/usr/bin/env bash
# test:critical [<crate>::<name> ...] — no args runs every Rust test once (also used as test:all).
# <crate>::<name> → integration test crates/<crate>/tests/<name>.rs if it exists, else lib tests under <name>::.
set -euo pipefail
cd "$(dirname "$0")/.."
. scripts/lib.sh

readonly THREADS="${TEST_WORKERS:-2}"

features_for() { [ "$1" = sb-engine ] && echo "--features=testkit" || true; }

run_crate() {
  local crate="$1"; shift
  has_crate "$crate" || { skip "test-$crate" "no crates/$crate/Cargo.toml"; return; }
  step "cargo test -p $crate $*"
  cargo test --locked -p "$crate" $(features_for "$crate") "$@" -- --test-threads="$THREADS"
}

run_named() {
  local crate="${1%%::*}" name="${1#*::}"
  if [ -f "crates/$crate/tests/$name.rs" ]; then run_crate "$crate" --test "$name"
  else run_crate "$crate" --lib "$name::"; fi
}

has_cargo || { skip tests "no Cargo.toml (no tests yet)"; exit 0; }
if [ $# -eq 0 ]; then
  run_crate sb-core
  run_crate sb-engine
  exit 0
fi
for spec in "$@"; do run_named "$spec"; done
