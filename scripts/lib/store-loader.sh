# Store-loader rule for check.sh (sourced after scripts/lib.sh): sb-engine reads JSON files only through store/,
# which caps the size, quarantines corrupt files and re-validates. Grep only, no extra tool.
readonly STORE_LOADER_SRC="crates/sb-engine/src"
readonly STORE_LOADER_RE='serde_json::(de::|Deserializer::|\{[^}]*)?\b(from_slice|from_reader)\b'

# "<file>|<one-line reason>"; an entry without a reason does not count.
readonly STORE_LOADER_ALLOW=(
  "crates/sb-engine/src/exclusions/tests.rs|test reads the saved file back as a Value to assert its on-disk shape"
)

store_loader_allowed() {
  local entry
  for entry in "${STORE_LOADER_ALLOW[@]}"; do
    [[ "$entry" == "$1|"?* ]] && return 0
  done
  return 1
}

store_loader_rule() {
  [ -d "$STORE_LOADER_SRC" ] || { skip store-loader "no $STORE_LOADER_SRC"; return; }
  step "store-loader rule ($STORE_LOADER_SRC outside store/)"
  local hits file line bad=0
  hits="$(grep -rnE --include='*.rs' "$STORE_LOADER_RE" "$STORE_LOADER_SRC" | grep -v "^$STORE_LOADER_SRC/store/" || true)"
  while IFS=: read -r file line _; do
    [ -n "$file" ] || continue
    store_loader_allowed "$file" && continue
    echo "FAIL: store-loader $file:$line parses JSON outside store/ (use the store loader, or allowlist with a reason)" >&2
    bad=1
  done <<<"$hits"
  return "$bad"
}
