#!/bin/sh
# M0-01 layout check (amended per docs/CODER-AGENT-GUIDE.md section 12.2)
#   --initial  one-time M0-01 state: backend/ and frontend/ hold only
#              README.md; deploy/ holds at least README.md + env.example
#   (default)  invariants that stay true as later modules add files
set -eu
fail=0
err() { echo "FAIL: $1"; fail=1; }

for d in backend frontend deploy legacy/v1-backend; do
  [ -d "$d" ] || err "missing directory $d"
done
[ -f .editorconfig ] || err "missing .editorconfig"
[ -f deploy/README.md ] || err "missing deploy/README.md"
[ -f deploy/env.example ] || err "missing deploy/env.example"
for rule in 'target/' 'node_modules/' '.next/' '.env*' '!.env*.example' '!deploy/env.example'; do
  grep -qxF "$rule" .gitignore 2>/dev/null || err ".gitignore missing line: $rule"
done

if [ "${1:-}" = "--initial" ]; then
  for d in backend frontend; do
    extra=$(find "$d" -type f ! -path "$d/README.md")
    [ -z "$extra" ] || { err "$d must hold only README.md initially:"; echo "$extra"; }
    [ -f "$d/README.md" ] || err "missing $d/README.md"
  done
fi

[ "$fail" -eq 0 ] && echo "layout ok" || exit 1
