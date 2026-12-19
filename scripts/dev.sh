#!/usr/bin/env bash
# dev (host side): starts the Vite browser preview detached and prints its URL. Stop: docker compose down web
# The real app runs only on Windows: scripts/build.sh app, then run out/app/*-setup.exe.
set -euo pipefail
cd "$(dirname "$0")/.."
. scripts/lib.sh
export MSYS_NO_PATHCONV=1
export_tree_env

has_frontend || { skip web "no package.json"; exit 0; }
docker compose up -d --wait --wait-timeout 90 web
echo "preview: http://localhost:${WEB_PORT:-5173}/"
