#!/usr/bin/env bash
set -euo pipefail
ROOT="${VOCUC_REPO_ROOT:-$(cd "$(dirname "$0")/../.." && pwd)}"
node "${ROOT}/frontend/scripts/acceptance_m0_13_checks.mjs"
