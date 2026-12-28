#!/usr/bin/env bash
# Faults branch only: runs the CT-04 pack once without a fault and once with each one.
cd backend || exit 1
cargo test -p catalog --test acceptance_ct_04 --no-run || exit 1
one() {
  out=$(CT04_FAULT=$1 timeout 200 cargo test -p catalog --test acceptance_ct_04 2>&1)
  code=$?
  {
    echo "== FAULT $1: exit $code"
    grep -E '^test .*FAILED|^test result' <<<"$out"
    grep -A4 'panicked at' <<<"$out" | grep -v RUST_BACKTRACE | cut -c1-330
  } >"/tmp/ct04-$1.txt"
}
export -f one
one none; cat /tmp/ct04-none.txt
all="v1 v2 v3 v4 v5 v6 v7 v8 v9 v10 v11 v12 r1 r2 r3 r4 r5 r6 r7 r8 r9 r10 r11 r12 r13 r14 r15"
xargs -P 2 -n 1 bash -c 'one "$0"' <<<"$all"
for f in $all; do cat "/tmp/ct04-$f.txt"; done
