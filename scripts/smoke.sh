#!/usr/bin/env bash
# smoke (host side): browser preview answers with the app root, then the engine smoke example exits 0. <= 2 min.
set -euo pipefail
cd "$(dirname "$0")/.."
. scripts/lib.sh
export MSYS_NO_PATHCONV=1
export_tree_env

readonly URL="http://localhost:${WEB_PORT:-5173}/"
readonly WAIT_SECS=90

smoke_web() {
  has_frontend || { skip web "no package.json"; return; }
  trap 'docker compose down web' EXIT
  step "web preview $URL"
  docker compose up -d --wait --wait-timeout "$WAIT_SECS" web
  curl -fsS --max-time 10 "$URL" | grep -q 'id="root"'
  echo "web: OK"
}

smoke_engine() {
  [ -f crates/sb-engine/examples/smoke.rs ] || { skip engine "no crates/sb-engine/examples/smoke.rs"; return; }
  step "engine smoke example"
  scripts/tc.sh cargo run --locked -p sb-engine --features testkit --example smoke
}

smoke_web
smoke_engine
echo "smoke: OK"
