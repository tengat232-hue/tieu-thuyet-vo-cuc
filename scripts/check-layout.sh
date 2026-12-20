#!/bin/sh
# M0-01 layout check: asserts acceptance criteria 3-5 (see work/specs/M0-01.md)
set -eu
fail=0
check_only() {
  dir="$1"; shift
  for f in "$@"; do
    [ -f "$dir/$f" ] || { echo "FAIL: missing $dir/$f"; fail=1; }
  done
  extra=$(find "$dir" -type f | grep -v -E "^$dir/($(echo "$@" | tr ' ' '|'))$" || true)
  [ -z "$extra" ] || { echo "FAIL: unexpected files in $dir:"; echo "$extra"; fail=1; }
}
check_only backend README.md
check_only frontend README.md
check_only deploy README.md env.example
[ -d legacy/v1-backend ] || { echo "FAIL: legacy/v1-backend missing"; fail=1; }
grep -qx 'target/' .gitignore || { echo "FAIL: .gitignore missing target/"; fail=1; }
grep -qx 'node_modules/' .gitignore || { echo "FAIL: .gitignore missing node_modules/"; fail=1; }
grep -qx '.next/' .gitignore || { echo "FAIL: .gitignore missing .next/"; fail=1; }
grep -qx '.env\*' .gitignore || { echo "FAIL: .gitignore missing .env*"; fail=1; }
grep -qx '!deploy/env.example' .gitignore || { echo "FAIL: .gitignore missing !deploy/env.example"; fail=1; }
[ -f .editorconfig ] || { echo "FAIL: .editorconfig missing"; fail=1; }
[ "$fail" -eq 0 ] && echo "layout ok" || exit 1
