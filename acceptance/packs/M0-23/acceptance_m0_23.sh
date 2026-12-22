#!/usr/bin/env bash
set -euo pipefail
cd "${VOCUC_REPO_ROOT:-$(dirname "$0")/../../..}"
node --test load/test/acceptance_m0_23.test.mjs
