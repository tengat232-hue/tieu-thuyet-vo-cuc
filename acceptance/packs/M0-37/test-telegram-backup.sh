#!/usr/bin/env bash
# M0-37: the encrypted daily backup goes to Telegram. Real PostgreSQL 18 and age, a stand-in for Telegram.
# PROTECTED (ADR-048): a module branch must not change it. Needs Docker, curl, openssl.
# The parts run side by side, each with its own HOME and its own stand-in; about four minutes.
# shellcheck disable=SC2015,SC2016,SC2030,SC2031,SC2317  # `fail` ends the script; every part is a subshell, called by its name
set -euo pipefail
cd "$(dirname "$0")/../.."
repo="$PWD"; backup="$repo/deploy/backup"; tg="$repo/scripts/tests/stand-in/telegram.py"
tmp="$(mktemp -d)"; PG=vocuc-postgres-1
if docker inspect "$PG" > /dev/null 2>&1; then echo "a container $PG exists: this is not a test machine" >&2; exit 1; fi
cleanup() {
  local p; for p in $(jobs -p); do kill "$p" 2> /dev/null || true; done
  for p in "$tmp"/*/tg/pid "$tmp"/*/other/pid; do [ ! -f "$p" ] || kill "$(cat "$p")" 2> /dev/null || true; done
  docker rm -f "$PG" > /dev/null 2>&1 || true
  chmod -R u+rwX "${tmp:?}"; rm -rf "${tmp:?}"
}
trap cleanup EXIT

SECRET="AAcanaryCANARYcanaryCANARYcanary_-x"; TOKEN="4242:$SECRET"; MARK="Đoạn văn bí mật của truyện"
printf '%s\n' "$SECRET" > "$tmp/secret"   # for grep -f: the parts run side by side, and one of them looks for the token in all arguments
unset VOCUC_TELEGRAM_API http_proxy https_proxy HTTP_PROXY HTTPS_PROXY ALL_PROXY all_proxy no_proxy NO_PROXY

# ---- helpers -------------------------------------------------------------------------------------
fail() {
  echo "FAIL $name: $*" >&2
  [ ! -f "$S/requests" ] || { echo "  requests:"; tail -n 12 "$S/requests" | cut -c1-300; } >&2
  tail -n 15 "$O" 2> /dev/null | cut -c1-300 >&2 || true
  exit 1
}
begin() {  # a HOME with the installed program, and a stand-in that knows the token
  name="$1"; W="$tmp/$name"; S="$W/tg"; O="$W/out"; HOME="$W/home"; B="$HOME/vocuc/backup"; F="$B/files"; T="$B/telegram"
  V="$HOME/vocuc/bin/vocuc-telegram"; export HOME; mkdir -p "$W" "$S"; cp -a "$tmp/template" "$HOME"; : > "$O"; : > "$W/all"
  printf '%s\n' "$TOKEN" > "$S/token"; : > "$S/requests"; stand_in "$S"; VOCUC_TELEGRAM_API="http://127.0.0.1:$(cat "$S/port")"; export VOCUC_TELEGRAM_API
}
stand_in() { python3 "$tg" serve "$@" > "$1/log" 2>&1 & echo $! > "$1/pid"; for _ in $(seq 100); do [ -f "$1/port" ] && return; sleep 0.1; done; fail "no stand-in"; }
run() {  # a program that never ends is stopped, and fails
  local c=0; if [ "$(type -t "$1")" = file ]; then set -- timeout -k 5 300 "$@"; fi
  "$@" > "$O" 2>&1 || c=$?; cat "$O" >> "$W/all"; return "$c"
}
good() { local c=0; run "$@" || c=$?; [ "$c" = 0 ] || fail "exit $c from: $*"; }
bad() { local c=0; run "$@" || c=$?; [ "$c" = 1 ] || fail "exit $c instead of 1 from: $*"; [ -s "$O" ] || fail "no reason given"; }
setup() { python3 "$tg" setup "$S" "$1" "$V"; }
connected() { good setup channel; : > "$S/requests"; }
rules() { printf '%s\n' "$@" > "$S/rules"; }   # without arguments: no fault
n() { grep -c "\"method\": \"$1\"" "$S/requests" || true; }
all() { wc -l < "$S/requests"; }
stamp() { date -u -d "$1" +%Y%m%dT%H%M%SZ; }
iso() { date -u -d "$1" +%Y-%m-%dT%H:%M:%SZ; }
make() { { printf 'age-encryption.org/v1\n'; head -c "$(($2 - 22))" /dev/urandom; } > "$F/$1"; chmod 600 "$F/$1"; }   # make NAME BYTES
unmake() { rm -f -- "${F:?}/${1:?}"; }
forget() { local x; for x in "$@"; do rm -f -- "${T:?}/${x:?}"; done; }   # sent, warned
sent() { cat "$T/sent" 2> /dev/null || true; }
lines() { sent | wc -l; }
took() { local s=$((SECONDS - $1)); { [ "$s" -ge "$2" ] && [ "$s" -le "$3" ]; } || fail "it took $s s, not $2 to $3"; }
names() { grep -o '"file": "[^"]*"' "$S/requests" | cut -d'"' -f4; }
clean() {  # nothing secret in what was shown, no crash text, no signs that control a terminal
  if grep -nF -f "$tmp/secret" "$W/all"; then fail "the token was shown"; fi
  if grep -nE 'Traceback|127\.0\.0\.1:[0-9]|api\.telegram\.org/(file/)?bot' "$W/all"; then fail "an address or a crash text was shown"; fi
  if LC_ALL=C grep -nP '[\x00-\x08\x0b\x0c\x0e-\x1f\x7f]' "$W/all"; then fail "control characters were shown"; fi
  if grep -rlF -f "$tmp/secret" "$HOME" | grep -vxF "$T/settings"; then fail "the token is in another file"; fi
  [ "$(stat -c %a "$T" "$T/settings" | tr '\n' ' ')" = "700 600 " ] || fail "modes: $(stat -c '%a %n' "$T" "$T/settings")"
}

# ---- the parts -----------------------------------------------------------------------------------
part_full_cycle() {
  begin full_cycle; connected
  export VOCUC_VDOCKER="$tmp/vdocker"; cp "$tmp/public" "$B/recipient"; install -m 700 "$AGE" "$HOME/vocuc/bin/age"
  good "$HOME/vocuc/bin/vocuc-backup"; local f m; f="$(ls "$F")"
  [ "$(stat -c %s "$F/$f")" -gt 38000000 ] || fail "the test database is too small for three parts"
  good "$V"
  [ "$(names)" = "$(printf '%s\n' "$f.01-of-03" "$f.02-of-03" "$f.03-of-03")" ] || fail "sent: $(names)"
  # caption: name, bytes and both checksums, as plain text; and the parts make no sound
  python3 - "$S/requests" "$F/$f" <<'P' || fail "caption or silence"
import hashlib, json, os, sys
whole = open(sys.argv[2], "rb").read()
docs = [r for r in map(json.loads, open(sys.argv[1])) if r["method"] == "sendDocument"]
for r in docs:
    c = r["fields"].get("caption", "")
    for text in (os.path.basename(sys.argv[2]), str(len(whole)), r["sha256"], hashlib.sha256(whole).hexdigest()):
        assert text in c, f"{text} is not in the caption {c!r}"
    assert str(r["fields"].get("disable_notification")).lower() in ("true", "1"), "a good file makes a sound"
    assert r["bytes"] <= 19_000_000, "a part is too large"
P
  [[ "$(sent)" =~ ^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9:]{8}Z\ $f\ 1[0-9]+\ 1[0-9]+\ 1[0-9]+$ ]] || fail "sent: $(sent)"
  for m in $(sent | cut -d' ' -f3-); do compgen -G "$S/stored/$m.*" > /dev/null || fail "message $m is not in the channel"; done
  [[ "$(cat "$B/fetched")" =~ ^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9:]{8}Z\ $f$ ]] || fail "fetched: $(cat "$B/fetched")"
  good "$HOME/vocuc/bin/vocuc-backup" status
  # as the owner restores it: the files of the chat, joined in the order of their names
  if grep -rlaE "$MARK|PGDMP" "$S/raw" "$S/stored"; then fail "table text left the server"; fi
  (cd "$S/stored"; for p in *; do mv "$p" "${p#*.}"; done; cat "$f".*) > "$W/joined"; unmake "$f"
  sql "create database again"; "$AGE" -d -i "$tmp/private" "$W/joined" | docker exec -i "$PG" pg_restore -U postgres -d again --exit-on-error || fail "restore"
  [ "$(sum)" = "$(sum again)" ] && [ "$(sum | cut -d' ' -f1)" = 1400 ] || fail "$(sum) / $(sum again)"
  clean
}

part_sizes() {
  begin sizes; connected; local a b c d e f p before
  a="vocuc-$(stamp '4 hours ago').dump.age"; b="vocuc-$(stamp '3 hours ago').dump.age"; c="vocuc-$(stamp '2 hours ago').dump.age"; d="vocuc-$(stamp '1 hour ago').dump.age"
  make "$c" 19000001; make "$a" 18999999; make "$d" 200000000; make "$b" 19000000
  good python3 "$tg" memory 100 "$V"
  [ "$(names)" = "$(echo "$a"; echo "$b"; printf "$c.%02d-of-02\n" 1 2; printf "$d.%02d-of-11\n" $(seq 11))" ] || fail "names or order: $(names)"
  (cd "$S/stored"; for p in *; do mv "$p" "${p#*.}"; done)
  for f in "$a" "$b" "$c" "$d"; do cat "$S/stored/$f"* | cmp - "$F/$f" || fail "$f is not the same after joining"; done
  [ "$(sent | cut -d' ' -f2)" = "$(printf '%s\n' "$a" "$b" "$c" "$d")" ] || fail "sent: $(sent)"
  # 51 parts are too many: nothing of it is sent
  e="vocuc-$(stamp now).dump.age"; make "$e" 22; truncate -s 950000001 "$F/$e"; before="$(n sendDocument)"
  bad "$V"; [ "$(n sendDocument)" = "$before" ] && [ "$(lines)" = 4 ] || fail "a backup of 51 parts was sent"
  clean
}

part_only_encrypted() {
  begin only_encrypted; connected; local good1 good2 plain x
  good1="vocuc-$(stamp '3 hours ago').dump.age"; plain="vocuc-$(stamp '2 hours ago').dump.age"; good2="vocuc-$(stamp '1 hour ago').dump.age"
  make "$good1" 5000; make "$good2" 5000
  printf 'PGDMP %s' "$MARK" > "$F/$plain"                                             # a plain dump with a right name
  { printf 'age-encryption.org/v1\n'; echo "$MARK"; } > "$W/elsewhere"
  ln -s "$W/elsewhere" "$F/vocuc-20260101T000000Z.dump.age"                           # a link, to a file that looks right
  ln -s "$T/settings" "$F/vocuc-20260102T000000Z.dump.age"
  mkdir "$F/vocuc-20260103T000000Z.dump.age"
  for x in $'vocuc-20260104T000000Z.dump.age\n' $'vocuc-20260105T000000Z.dump.age\nx' "vocuc-20260106T000000Z.dump.age.bak" "xvocuc-20260107T000000Z.dump.age" \
    "vocuc-٢٠٢٦٠١٠٨T000000Z.dump.age" "notes.txt"; do cp "$W/elsewhere" "$F/$x"; done  # good content, wrong names
  bad "$V"
  [ "$(names)" = "$(printf '%s\n' "$good1" "$good2")" ] || fail "sent: $(names)"
  if grep -rlaE "$MARK|PGDMP" "$S/raw" "$S/stored"; then fail "text that is not encrypted left the server"; fi
  [ "$(sent | cut -d' ' -f2)" = "$(printf '%s\n' "$good1" "$good2")" ] || fail "sent: $(sent)"
  [ "$(wc -l < "$B/fetched")" = 2 ] || fail "fetched: $(cat "$B/fetched")"
  clean
}

part_proof() {
  begin proof; connected; local f fault; f="vocuc-$(stamp '1 hour ago').dump.age"; make "$f" 20000000
  for fault in "download 1 damage" "download 1 cut" "sendDocument 1 forget"; do   # each only in the first of two parts
    rules "$fault"; bad "$V"
    [ "$(lines)" = 0 ] && [ ! -s "$B/fetched" ] || fail "[$fault] counts as sent"
  done
  rules "download 1 pass" "download 1 damage"; bad "$V"; [ "$(lines)" = 0 ] || fail "only the first part is proven"
  rules; : > "$S/requests"; good "$V"
  [ "$(names)" = "$(printf '%s\n' "$f.01-of-02" "$f.02-of-02")" ] || fail "not all of it was sent again: $(names)"
  [ "$(lines)" = 1 ] && [ "$(wc -l < "$B/fetched")" = 1 ] || fail "sent: $(sent)"
  clean
}

part_nothing_to_do() {
  begin nothing_to_do; good setup channel
  [ "$(n sendMessage)" = 1 ] && [ "$(n sendDocument)" = 0 ] || fail "setup sends one test message, and no backup"
  if grep -qF -- '"chat_id": "-1009999999999"' "$S/requests" || grep -qF -- '"chat_id": -1009999999999' "$S/requests"; then fail "it took the channel of somebody else"; fi
  good "$V" check
  make "vocuc-$(stamp '1 hour ago').dump.age" 5000; good "$V"; : > "$S/requests"
  good "$V"; good "$V"; [ "$(all)" = 0 ] || fail "requests although there is nothing to do"
  local c=0; run "$V" chekc || c=$?; [ "$c" != 0 ] && [ "$(all)" = 0 ] || fail "an unknown command is accepted"
  clean
}

part_errors_quick() {
  begin errors_quick; connected; local f s fault pid; f="vocuc-$(stamp '1 hour ago').dump.age"; make "$f" 40000000
  for fault in "status 401" "status 403" "status 400"; do
    rules "* * $fault"; : > "$S/requests"; s=$SECONDS; bad "$V"; took "$s" 0 10; [ "$(n sendDocument)" = 1 ] || fail "$fault was tried $(n sendDocument) times"
    case "$fault" in *401) s="vocuc-telegram setup" ;; *) s="vocuc-telegram check" ;; esac; grep -qF "$s" "$O" || fail "$fault: it does not say what to do: $s"
  done
  rules "* * retry 3600"; : > "$S/requests"; s=$SECONDS; bad "$V"; took "$s" 0 10; [ "$(n sendDocument)" = 1 ] || fail "retry 3600: $(n sendDocument) requests"
  [ "$(lines)" = 0 ] || fail "sent: $(sent)"
  # killed during the second of three parts: the next run sends all of it
  rules "sendDocument 1 pass" "sendDocument 1 hang"; "$V" > "$W/killed" 2>&1 & pid=$!
  for _ in $(seq 300); do [ -f "$S/hanging" ] && break; sleep 0.1; done; [ -f "$S/hanging" ] || fail "it never came to the second part"
  # meanwhile the token is neither in an argument nor in the environment of any process
  { cat /proc/[0-9]*/cmdline /proc/[0-9]*/environ 2> /dev/null || true; } | tr '\0' '\n' > "$W/processes"
  grep -q vocuc-telegram "$W/processes" || fail "the test does not see the program"
  if grep -qF -f "$tmp/secret" "$W/processes"; then fail "the token is in an argument or in the environment"; fi
  kill -KILL "$pid"; wait "$pid" 2> /dev/null || true; cat "$W/killed" >> "$W/all"; [ "$(lines)" = 0 ] || fail "sent: $(sent)"
  rules "sendDocument 1 retry 2"; : > "$S/requests"; s=$SECONDS; good "$V"; took "$s" 2 30
  [ "$(names | sort -u)" = "$(printf "$f.%02d-of-03\n" 1 2 3)" ] && [ "$(lines)" = 1 ] || fail "after the kill: $(names)"
  [ -z "$(find "$HOME" -newer "$S/token" -type f -size +100k ! -path "$F/*")" ] || fail "a part was written to the disk"
  clean
}

part_error_500() {     # 5, 20 and 60 s between four tries, then it gives up
  begin error_500; connected; make "vocuc-$(stamp '1 hour ago').dump.age" 5000
  rules "* * status 500"; local s=$SECONDS; bad "$V"; took "$s" 85 110; [ "$(n sendDocument)" = 4 ] || fail "$(n sendDocument) tries instead of 4"
  [ "$(lines)" = 0 ] || fail "sent: $(sent)"
  python3 - "$S/requests" <<'P' || fail "the pauses"
import json, sys
t = [r["time"] for r in map(json.loads, open(sys.argv[1])) if r["method"] == "sendDocument"]
for got, want in zip((b - a for a, b in zip(t, t[1:])), (5, 20, 60)):
    assert want - 0.5 <= got <= want + 6, f"{got:.1f} s instead of {want}"
P
  rules; good "$V"; [ "$(lines)" = 1 ] || fail "the next run does not repair it"; clean
}
part_error_heals() {   # errors in every step of the way, then it works
  begin error_heals; connected; local f; f="vocuc-$(stamp '1 hour ago').dump.age"; make "$f" 5000000
  rules "sendDocument 1 status 502" "sendDocument 1 drop" "getFile 1 status 500" "download 1 drop"; good "$V"
  [ "$(lines)" = 1 ] && cmp "$S"/stored/*."$f" "$F/$f" || fail "sent: $(sent)"; clean
}
part_no_answer() {
  begin no_answer; connected; make "vocuc-$(stamp '1 hour ago').dump.age" 5000
  rules "* * hang"; local s=$SECONDS; bad "$V"; took "$s" 85 240; [ "$(lines)" = 0 ] || fail "sent: $(sent)"; clean
}
part_retry_budget() {  # five minutes in all, not for each answer: 151 s fit once
  begin retry_budget; connected; make "vocuc-$(stamp '1 hour ago').dump.age" 5000
  rules "* * retry 151"; local s=$SECONDS; bad "$V"; took "$s" 151 175; [ "$(n sendDocument)" = 2 ] || fail "$(n sendDocument) tries instead of 2"; clean
}

part_address() {
  begin address; connected; make "vocuc-$(stamp '1 hour ago').dump.age" 5000
  mkdir "$W/other"; printf '%s\n' "$TOKEN" > "$W/other/token"; stand_in "$W/other"; local p q s a x; p="$(cat "$S/port")"; q="$(cat "$W/other/port")"
  for a in "http://example.org" "http://127.0.0.1.example.org" "https://127.0.0.1@example.org" "https://127.0.0.1:$q" "http://127.0.0.1:$p@127.0.0.1:$q" \
    "http://x@127.0.0.1:$q" "http://localhost:$q" "http://127.1:$q" "http://127.0.0.1:$q/x" "http://127.0.0.1:$q?x" "http://127.0.0.1:$q#x" "http://127.0.0.1:$q"$'\n' \
    "http://127.0.0.2:$q" "http://127.0.0.1" "http://127.0.0.1:" "127.0.0.1:$q" ""; do
    s=$SECONDS; VOCUC_TELEGRAM_API="$a" run "$V" && fail "[$a] is accepted" || true; took "$s" 0 4
    [ ! -s "$W/other/requests" ] || fail "[$a] reached another place"
  done
  [ "$(all)" = 0 ] || fail "a request in spite of a wrong address"
  rules "sendDocument * redirect http://127.0.0.1:$q"; run "$V" && fail "a redirect counts as success" || true
  [ ! -s "$W/other/requests" ] || fail "it followed a redirect"; [ "$(lines)" = 0 ] || fail "sent: $(sent)"; rules
  x="http://127.0.0.1:$q"
  good env http_proxy="$x" https_proxy="$x" HTTP_PROXY="$x" HTTPS_PROXY="$x" ALL_PROXY="$x" all_proxy="$x" "$V"
  [ ! -s "$W/other/requests" ] && [ "$(lines)" = 1 ] || fail "it used the proxy of the environment"
  clean
}

part_real_address() {  # without the test address: only the right host, only with a right certificate. Python 3.9, as on the server
  begin real_address; connected; make "vocuc-$(stamp '1 hour ago').dump.age" 5000; local x
  for x in "tls api.telegram.org" "wrong example.org"; do
    openssl req -x509 -newkey rsa:2048 -nodes -days 2 -keyout "$W/${x% *}.key" -out "$W/${x% *}.crt" -subj "/CN=${x#* }" \
      -addext "subjectAltName=DNS:${x#* }" -addext basicConstraints=critical,CA:TRUE 2> /dev/null
  done
  box() {  # box NAME CERT TRUSTED: the program and a TLS server in one container without a network
    X="$W/box-$1"; mkdir "$X"; cp "$S/token" "$X/"
    docker run --rm --network none --add-host api.telegram.org:127.0.0.1 --sysctl net.ipv4.ip_unprivileged_port_start=0 -u "$(id -u):$(id -g)" \
      -e HOME="$HOME" -e PYTHONDONTWRITEBYTECODE=1 ${3:+-e SSL_CERT_FILE="$3"} -v "$W:$W" -v "$repo:$repo:ro" python:3.9-slim sh -c '
        python3 "$1" serve "$2" --tls "$3.crt" "$3.key" --port 443 > "$2/log" 2>&1 & for i in $(seq 100); do [ -f "$2/port" ] && break; sleep 0.1; done; exec "$4"' \
      box "$tg" "$X" "$W/$2" "$V"
  }
  run box unknown tls "" && fail "it trusts any certificate" || true; [ ! -s "$W/box-unknown/requests" ] || fail "it trusts any certificate"
  run box name wrong "$W/wrong.crt" && fail "it does not compare the name in the certificate" || true
  [ ! -s "$W/box-name/requests" ] || fail "it does not compare the name in the certificate"; [ "$(lines)" = 0 ] || fail "sent: $(sent)"
  good box right tls "$W/tls.crt"; grep -q sendDocument "$W/box-right/requests" && [ "$(lines)" = 1 ] || fail "the right server is not used"
  grep -qi '^host: api.telegram.org' "$W/box-right/raw/1" || fail "another host name"
  clean
}

part_channel() {
  begin channel; local m before
  refused() { bad setup "$1"; [ ! -e "$T/settings" ] || fail "$2: settings were written"; [ "$(n sendMessage)" = 0 ] || fail "$2: a message was sent"; }
  refused group "a group"; refused private "a private chat"
  refused typo "a token with a space"; if grep -qE 'canaryCANARY' "$O"; then fail "a mistyped token was shown"; fi
  echo '{"username": "vocuc_public"}' > "$S/chat"; refused channel "a public channel"; echo '{}' > "$S/chat"
  for m in '"can_post_messages": false' '"can_delete_messages": true' '"can_edit_messages": true' '"can_invite_users": true' '"can_promote_members": true' \
    '"status": "member"' '"status": "left"'; do echo "{$m}" > "$S/member"; refused channel "$m"; done; echo '{}' > "$S/member"
  rules "getMe * status 401"; refused channel "a wrong token"; rules "sendMessage * status 403"; bad setup channel; [ ! -e "$T/settings" ] || fail "the test message failed, settings were written"
  rules; : > "$S/requests"; good setup channel; [ "$(n sendMessage)" = 1 ] || fail "no test message"; good "$V" check
  # later the owner changes something in the channel: `check` says it, and a failed setup keeps the old settings
  before="$(sha256sum "$T/settings")"
  echo '{"username": "vocuc_public"}' > "$S/chat"; bad "$V" check; echo '{}' > "$S/chat"
  for m in '"can_post_messages": false' '"can_delete_messages": true' '"can_edit_messages": true' '"can_invite_users": true' '"can_promote_members": true'; do
    echo "{$m}" > "$S/member"; bad "$V" check; bad setup channel; done; echo '{}' > "$S/member"
  [ "$(sha256sum "$T/settings")" = "$before" ] || fail "a failed setup changed the settings"; good "$V" check
  clean
}

part_watch() {
  begin watch; connected; local f g; f="vocuc-$(stamp '31 hours ago').dump.age"; g="vocuc-$(stamp '1 hour ago').dump.age"
  speaks() { : > "$S/requests"; run "$V" || true; [ "$(n sendMessage)" = "$1" ] || fail "$2: $(n sendMessage) messages instead of $1"; }
  last() { echo "$(iso "$1") $f 101" > "$T/sent"; forget warned; }
  make "$f" 5000
  last '29 hours ago 59 minutes ago'; speaks 0 "after 29:59"
  last '30 hours ago 1 minute ago'; speaks 1 "after 30:01"
  python3 - "$S/requests" "$f" <<'P' || fail "the words of the warning, or its sound"
import json, sys
r = [r for r in map(json.loads, open(sys.argv[1])) if r["method"] == "sendMessage"][0]["fields"]
assert "Sao lưu KHÔNG thành công" in r["text"] and "Bản cuối cùng:" in r["text"] and sys.argv[2] in r["text"], r
assert str(r.get("disable_notification", False)).lower() in ("false", "0"), "a warning without a sound"
P
  speaks 0 "a second time on one day"
  iso '23 hours ago 59 minutes ago' > "$T/warned"; speaks 0 "after 23:59"; iso '24 hours ago 1 minute ago' > "$T/warned"; speaks 1 "the next day"; speaks 0 "again on the next day"
  # a warning that did not arrive does not count
  last '31 hours ago'; rules "sendMessage * status 403"; speaks 1 "a warning that fails"; rules; speaks 1 "after a warning that failed"
  # what counts is the last success, not the last try, and the newest line, also when sending fails for good
  { echo "$(iso '80 hours ago') $f 99"; echo "$(iso '31 hours ago') $f 101"; } > "$T/sent"; forget warned
  printf 'PGDMP' > "$F/$g"; speaks 1 "nothing new could be sent"; [ "$(n sendDocument)" = 0 ] || fail "a plain file was sent"; unmake "$g"
  make "$g" 5000; rules "sendDocument * status 400"; forget warned; speaks 1 "sending is refused"; rules; unmake "$g"
  { echo "$(iso '80 hours ago') $f 99"; echo "$(iso '1 hour ago') $f 101"; } > "$T/sent"; forget warned; speaks 0 "an old line before a new one"; [ "$(all)" = 0 ] || fail "requests without a reason"
  # never sent since setup
  forget sent warned; unmake "$f"; touch -d '29 hours ago 59 minutes ago' "$T/settings"; speaks 0 "29:59 after setup"
  touch -d '30 hours ago 1 minute ago' "$T/settings"; speaks 1 "30:01 after setup"; speaks 0 "a second time after setup"
  # a backup that arrives in this run is a success: no warning
  forget warned; make "$g" 5000; speaks 0 "a backup has just arrived"; [ "$(n sendDocument)" = 1 ] || fail "nothing was sent"
  clean
}

part_install_and_readme() {
  begin install_and_readme; local u text
  [ "$(stat -c %a "$V")" = 700 ] || fail "vocuc-telegram: mode $(stat -c %a "$V")"
  u="$HOME/.config/systemd/user"; [ -f "$u/vocuc-telegram.service" ] && [ -f "$u/vocuc-telegram.timer" ] || fail "the units are not installed"
  grep -qx 'ExecStart=%h/vocuc/bin/vocuc-telegram' "$u/vocuc-telegram.service" && grep -qx 'NoNewPrivileges=yes' "$u/vocuc-telegram.service" || fail "the service"
  grep -q '^Persistent=true' "$u/vocuc-telegram.timer" || fail "a missed run is not made up for"
  if grep -qE '(^| )(enable|start|restart|--now)( |$)' "$tmp/systemctl"; then fail "the installer started or enabled something"; fi
  [ ! -e "$T/settings" ] || fail "the installer wrote settings"
  if command -v systemd-analyze > /dev/null; then
    good systemd-analyze calendar --iterations=3 "$(sed -n 's/^OnCalendar=//p' "$u/vocuc-telegram.timer")"
    python3 - "$O" <<'P' || fail "the timer does not run every hour"
import datetime, re, sys
t = sorted({datetime.datetime.fromisoformat(x) for x in re.findall(r"(\d{4}-\d\d-\d\d \d\d:\d\d:\d\d)", open(sys.argv[1]).read())})
assert len(t) >= 3 and any((b - a).total_seconds() == 3600 for a, b in zip(t, t[1:]))
P
  fi
  bad "$V"; bad "$V" check; grep -q 'vocuc-telegram setup' "$O" || fail "without settings it does not say what to do"; [ "$(all)" = 0 ] || fail "requests without settings"
  for text in "Send to Telegram" BotFather /revoke "vocuc-telegram setup" "vocuc-telegram check" "Saved Messages" "-of-" "enable --now vocuc-telegram.timer" "disable --now vocuc-telegram.timer"; do
    grep -qF -- "$text" "$backup/README.md" || fail "README: no $text"; done
  if grep -rnE '[0-9]{6,}:[A-Za-z0-9_-]{30,}' "$backup"; then fail "a token in the repository"; fi
}

# ---- what all parts need ------------------------------------------------------------------------
name=prepare; S="$tmp/none"; O="$tmp/out"
for f in vocuc-telegram.py vocuc-telegram.service vocuc-telegram.timer; do [ -f "$backup/$f" ] || fail "deploy/backup/$f is missing"; done
mkdir -p "$tmp/template" "$tmp/no-units"; printf '#!/bin/sh\necho "$*" >> "%s"\n' "$tmp/systemctl" > "$tmp/no-units/systemctl"; chmod 755 "$tmp/no-units/systemctl"; : > "$tmp/systemctl"
HOME="$tmp/template" PATH="$tmp/no-units:$PATH" "$backup/install.sh" > "$O" 2>&1 || fail "install.sh"
(part_install_and_readme); echo "ok   install_and_readme"
docker run -d --name "$PG" -e POSTGRES_PASSWORD=x -e POSTGRES_DB=vocuc postgres:18 > /dev/null & started=$!
docker pull -q python:3.9-slim > /dev/null & pulled=$!
case "$(uname -m)" in
  x86_64)  arch=amd64; hash=63d2f666efd5456eff86c956449ecb322f2b6eb6c5a5af4714ebb318650867cd ;;
  aarch64) arch=arm64; hash=2d6f8a8c3eb30f365103993601a71fce71e57eeccf6a4c43c42192f899eab436 ;;
esac
curl -fsSL --retry 5 -o "$tmp/age.tgz" "https://github.com/FiloSottile/age/releases/download/v1.4.0/age-v1.4.0-linux-$arch.tar.gz"
echo "$hash  $tmp/age.tgz" | sha256sum -c --quiet -
tar xzf "$tmp/age.tgz" -C "$tmp"; AGE="$tmp/age/age"; "$tmp/age/age-keygen" -o "$tmp/private" 2> /dev/null; sed -n 's/^# public key: //p' "$tmp/private" > "$tmp/public"
printf '#!/bin/sh\nexec docker "$@"\n' > "$tmp/vdocker"; chmod 755 "$tmp/vdocker"
wait "$started" || fail "PostgreSQL"; wait "$pulled" || fail "the image with Python 3.9"
for i in $(seq 60); do docker exec "$PG" pg_isready -h 127.0.0.1 -U postgres -d vocuc > /dev/null 2>&1 && break; [ "$i" != 60 ] || fail "PostgreSQL does not start"; sleep 1; done
sql() { docker exec -i "$PG" psql -v ON_ERROR_STOP=1 -U postgres -d "${2:-vocuc}" -qAtc "$1"; }
sum() { sql "select count(*) || ' ' || md5(string_agg(md5(c::text), '|' order by id)) from catalog.chapters c" "${1:-vocuc}"; }
sql "create schema catalog; create table catalog.chapters (id int primary key, title text not null, content bytea);
     insert into catalog.chapters select n, '$MARK ' || n, (select string_agg(decode(md5(n || '.' || i), 'hex'), '') from generate_series(1, 1900) i) from generate_series(1, 1400) n"

# ---- run them side by side ----------------------------------------------------------------------
parts=(full_cycle sizes only_encrypted proof nothing_to_do errors_quick error_500 error_heals no_answer retry_budget address real_address channel watch)
if [ -n "${ONLY:-}" ]; then read -ra parts <<< "$ONLY"; echo "ONLY: $ONLY; this is not the whole test"; fi   # to look for one mistake
declare -A pids
for p in "${parts[@]}"; do ("part_$p") > "$tmp/$p.log" 2>&1 & pids[$p]=$!; done
failed=0
for p in "${parts[@]}"; do if wait "${pids[$p]}"; then echo "ok   $p"; else failed=1; echo "FAILED $p"; cat "$tmp/$p.log"; fi; done
[ "$failed" = 0 ] || exit 1
[ -z "${ONLY:-}" ] || exit 3
echo "all Telegram backup tests passed"
