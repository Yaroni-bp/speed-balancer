#!/usr/bin/env bash
# Container side, wraps every tc.sh command. All trees mount at /app and share the target volume, so cargo's
# mtime fingerprints can't tell trees apart; after a run from another tree, workspace crates are rebuilt.
# Usage: scripts/tree-guard.sh <cmd> [args]
set -uo pipefail

readonly TARGET="${CARGO_TARGET_DIR:-/app/target}"
readonly MARKER="$TARGET/.sb-tree"
readonly TREE="${SB_TREE:-main}"

member_names() {
  local manifest
  for manifest in crates/*/Cargo.toml src-tauri/Cargo.toml; do
    [ -f "$manifest" ] && sed -n 's/^name *= *"\(.*\)"/\1/p' "$manifest" | head -1
  done
}

# Cargo 1.100 build-dir layout: <target>/[<triple>/]<profile>/build/<package>/<hash>/fingerprint/.
member_build_dirs() {
  local name
  for name in $(member_names); do
    printf '%s\n' "$TARGET"/*/build/"$name" "$TARGET"/*/*/build/"$name"
  done
}

# Member fingerprints written after our last run ended come from a run without this guard (older scripts).
foreign_build_since_marker() {
  local dir
  while read -r dir; do
    [ -d "$dir" ] || continue
    [ -n "$(find "$dir" -path '*/fingerprint/*' -newer "$MARKER" -print -quit)" ] && return 0
  done < <(member_build_dirs)
  return 1
}

needs_reset() {
  [ -d "$TARGET" ] || return 1
  [ -f "$MARKER" ] || return 0
  [ "$(cat "$MARKER")" != "$TREE" ] || foreign_build_since_marker
}

# Drops only the workspace members' fingerprints; registry deps stay fresh.
reset_member_fingerprints() {
  local dir
  while read -r dir; do
    [ -d "$dir" ] && rm -rf "$dir"/*/fingerprint
  done < <(member_build_dirs)
  echo "tree-guard: tree=$TREE; last build came from another tree, workspace crates will rebuild"
}

if needs_reset; then reset_member_fingerprints; fi
[ -d "$TARGET" ] && echo "$TREE" > "$MARKER"
"$@"
rc=$?
[ -d "$TARGET" ] && touch "$MARKER"
exit "$rc"
