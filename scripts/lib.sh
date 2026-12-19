# Shared helpers for scripts/*.sh (sourced, not executed).
readonly WIN_TARGET="x86_64-pc-windows-msvc"

skip() { echo "SKIP $1 reason=$2"; }
step() { echo "== $1"; }
has_cargo() { [ -f Cargo.toml ]; }
has_crate() { [ -f "crates/$1/Cargo.toml" ]; }
has_frontend() { [ -f package.json ]; }

# ipstack's build.rs copies wintun.dll into <target>/<triple>/<profile>/examples/ and fails if it is missing.
prep_win_target_dirs() {
  local dir="${CARGO_TARGET_DIR:-$PWD/target}/$WIN_TARGET"
  mkdir -p "$dir/debug/examples" "$dir/release/examples"
}

# Host side: SB_TREE names this checkout ("main" or the linked worktree's folder); a worktree gets its own
# node_modules volume via compose's SB_NODE_MODULES. The main tree keeps the original volume.
export_tree_env() {
  local git_dir common_dir
  git_dir="$(cd "$(git rev-parse --git-dir)" && pwd)"
  common_dir="$(cd "$(git rev-parse --git-common-dir)" && pwd)"
  if [ "$git_dir" = "$common_dir" ]; then
    export SB_TREE=main
    unset SB_NODE_MODULES
    return
  fi
  SB_TREE="$(basename "$PWD" | tr 'A-Z' 'a-z' | tr -c 'a-z0-9_.\n-' '-')"
  export SB_TREE SB_NODE_MODULES=tree-node-modules
}
