#!/usr/bin/env bash
# Points this clone's git hooks at scripts/hooks (repo-local setting only).
set -euo pipefail
cd "$(dirname "$0")/.."
git config core.hooksPath scripts/hooks
echo "hooks: core.hooksPath=scripts/hooks (pre-commit: gitleaks on staged changes)"
