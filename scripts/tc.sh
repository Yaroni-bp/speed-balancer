#!/usr/bin/env bash
# Host entry: runs one command in a throwaway toolchain container, labelled so test-run.sh can stop it.
# Usage: .claude/scripts/test-run.sh -- scripts/tc.sh scripts/check.sh
set -euo pipefail
cd "$(dirname "$0")/.."
. scripts/lib.sh
export MSYS_NO_PATHCONV=1
export_tree_env
# Cargo jobs follow the wrapper's worker count (halved on an overload retry), capped at the 6-CPU limit.
jobs="${TEST_WORKERS:-6}"
[ "$jobs" -gt 6 ] && jobs=6
exec docker compose run --rm -T -e TEST_WORKERS -e CARGO_BUILD_JOBS="$jobs" -e SB_TREE \
  --label "claude.run=${CLAUDE_RUN_ID:-manual}" toolchain scripts/tree-guard.sh "$@"
