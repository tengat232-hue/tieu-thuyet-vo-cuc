#!/usr/bin/env bash
# M0-36: the backup scripts for real: PostgreSQL 18, age, sshd, and a throwaway HOME.
# PROTECTED (ADR-048): a module branch must not change it. Needs Docker, sshd, curl.
# shellcheck disable=SC2015,SC2016  # `fail` ends the script; the fakes expand their variables themselves
set -euo pipefail
cd "$(dirname "$0")/../.."
backup="$PWD/deploy/backup"
tmp="$(mktemp -d)"; PG=vocuc-postgres-1; name=start; port=$((20000 + RANDOM % 10000))
cleanup() { [ ! -f "$tmp/sshd.pid" ] || kill "$(cat "$tmp/sshd.pid")" 2> /dev/null || true; docker rm -f "$PG" > /dev/null 2>&1 || true; chmod -R u+rwX "${tmp:?}"; rm -rf "${tmp:?}"; }
fail() { echo "FAIL $name: $*" >&2; tail -n 30 "$tmp/out" "$HOME/vocuc/backup/backup.log" >&2 2> /dev/null || true; exit 1; }
ok() { echo "ok   $name"; }
if docker inspect "$PG" > /dev/null 2>&1; then echo "a container $PG exists: this is not a test machine" >&2; exit 1; fi
trap cleanup EXIT

export HOME="$tmp/server"; B="$HOME/vocuc/backup"; F="$B/files"; T="$tmp/second"; mkdir -p "$HOME/vocuc/bin" "$HOME/tmp" "$T"
export TMPDIR="$HOME/tmp"
MARK="Đoạn văn bí mật của truyện"
day() { date -u -d "$1 days ago" +%Y%m%d; }
run() { "$@" > "$tmp/out" 2>&1; }
good() { run "$@" || fail "exit $? from: $*"; }
bad() { if run "$@"; then fail "exit 0 from: $*"; fi; }

# ---- the tools: PostgreSQL, age, sshd -----------------------------------------------------------
pg_ready() { for _ in $(seq 60); do docker exec "$PG" pg_isready -h 127.0.0.1 -U postgres -d vocuc > /dev/null 2>&1 && return; sleep 1; done; fail "PostgreSQL does not start"; }
docker run -d --name "$PG" -e POSTGRES_PASSWORD=x -e POSTGRES_DB=vocuc postgres:18 > /dev/null; pg_ready
sql() { docker exec -i "$PG" psql -v ON_ERROR_STOP=1 -U postgres -d "${2:-vocuc}" -qAtc "$1"; }
sql "create schema catalog; create table catalog.chapters (id int primary key, title text not null unique, content jsonb);
     insert into catalog.chapters select n, 'Chương ' || n, jsonb_build_object('t', '$MARK ' || n || repeat(md5(n::text), 20)) from generate_series(1, 3000) n"
sum() { sql "select count(*) || ' ' || md5(string_agg(c::text, '|' order by id)) from catalog.chapters c" "${1:-vocuc}"; }

case "$(uname -m)" in
  x86_64)  arch=amd64; hash=63d2f666efd5456eff86c956449ecb322f2b6eb6c5a5af4714ebb318650867cd ;;
  aarch64) arch=arm64; hash=2d6f8a8c3eb30f365103993601a71fce71e57eeccf6a4c43c42192f899eab436 ;;
esac
curl -fsSL --retry 5 -o "$tmp/age.tgz" "https://github.com/FiloSottile/age/releases/download/v1.4.0/age-v1.4.0-linux-$arch.tar.gz"
echo "$hash  $tmp/age.tgz" | sha256sum -c --quiet -
tar xzf "$tmp/age.tgz" -C "$tmp"; AGE="$tmp/age/age"; "$tmp/age/age-keygen" -o "$tmp/private" 2> /dev/null

# A Docker command that can break the dump: $tmp/cut (keep so many bytes), $tmp/slow (seconds before the end)
cat > "$tmp/vdocker" <<S
#!/usr/bin/env bash
case " \$* " in *" pg_dump "*)
  if [ -f "$tmp/cut" ]; then docker "\$@" | head -c "\$(cat "$tmp/cut")"; exit 0; fi
  if [ -f "$tmp/slow" ]; then s="\$(cat "$tmp/slow")"; docker "\$@" || exit; touch "$tmp/dumping"; sleep "\$s"; exit 0; fi ;;
esac
exec docker "\$@"
S
chmod 755 "$tmp/vdocker"; export VOCUC_VDOCKER="$tmp/vdocker"
wait_for_dump() { for _ in $(seq 200); do [ -f "$tmp/dumping" ] && return; sleep 0.1; done; fail "the dump never started"; }

# ---- the server ---------------------------------------------------------------------------------
name=install
install -d -m 700 "$B"; mkdir "$tmp/no-units"
cat > "$tmp/no-units/systemctl" <<S
#!/usr/bin/env bash
echo "\$*" >> "$tmp/systemctl"
S
chmod 755 "$tmp/no-units/systemctl"; : > "$tmp/systemctl"
PATH="$tmp/no-units:$PATH" good "$backup/install.sh"
[ -x "$HOME/vocuc/bin/vocuc-backup" ] || fail "vocuc-backup is not installed"
for u in service timer; do [ -f "$HOME/.config/systemd/user/vocuc-backup.$u" ] || fail "no unit vocuc-backup.$u"; done
if grep -qE '(^| )(enable|start|restart|--now)( |$)' "$tmp/systemctl"; then fail "it started or enabled something"; fi
if command -v systemd-analyze > /dev/null; then for u in "$backup"/*.timer; do t="$(sed -n 's/^OnCalendar=//p' "$u")"; [ -z "$t" ] || good systemd-analyze calendar "$t"; done; fi
for u in vocuc-backup vocuc-fetch; do grep -q '^Persistent=true' "$backup/$u.timer" || fail "$u: a missed run is not made up for"; done
for line in '^ProtectSystem=strict' '^NoNewPrivileges=yes' '^User=[a-z]'; do grep -qE "$line" "$backup/vocuc-fetch.service" || fail "vocuc-fetch.service: no $line"; done
V="$HOME/vocuc/bin/vocuc-backup"; ok

name=readme
for text in 2d6f8a8c3eb30f365103993601a71fce71e57eeccf6a4c43c42192f899eab436 63d2f666efd5456eff86c956449ecb322f2b6eb6c5a5af4714ebb318650867cd 'restrict,command=' age-keygen; do grep -qF -- "$text" "$backup/README.md" || fail "no $text"; done
if grep -vE '127\.0\.0\.1' "$backup"/* | grep -E '\b([0-9]{1,3}\.){3}[0-9]{1,3}\b'; then fail "an address"; fi; ok

files() { { find "$F" -mindepth 1 -printf '%f\n' 2> /dev/null || true; } | sort; }
no_plaintext() {  # everything on both machines except the scripts, also hidden and temporary files
  if grep -rlaE "$MARK|PGDMP" "$HOME" "$T" 2> /dev/null | grep -v "^$HOME/vocuc/bin/" > "$tmp/found"; then fail "unencrypted: $(cat "$tmp/found")"; fi
}
refused() {  # a run that must fail, say why, and change nothing
  sleep 1.1   # a new second: "this name exists" must not be the reason
  local before lines=0; before="$(files)"; [ ! -f "$B/backup.log" ] || lines="$(wc -l < "$B/backup.log")"
  bad "$V"; [ "$(files)" = "$before" ] || fail "files changed: $(files)"
  [ "$(wc -l < "$B/backup.log")" -gt "$lines" ] || fail "no reason in backup.log"; no_plaintext
}

name=refuses_without_age_or_key
sed -n 's/^# public key: //p' "$tmp/private" > "$tmp/public"; cp "$tmp/public" "$B/recipient"; refused            # no age
install -m 700 "$AGE" "$HOME/vocuc/bin/age"
rm "$B/recipient"; refused
for text in "" "not a key" "age1qqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqq"; do printf '%s\n' "$text" > "$B/recipient"; refused; done
cp "$tmp/public" "$B/recipient"; bad "$V" status; ok

name=backup
good "$V"; [ "$(files | wc -l)" = 1 ] || fail "files: $(files)"
one="$(files)"; [[ "$one" =~ ^vocuc-[0-9]{8}T[0-9]{6}Z\.dump\.age$ ]] || fail "name $one"
[ "$(stat -c %a "$F/$one")" = 600 ] && [ "$(stat -c %a "$B")" = 700 ] || fail "modes"
[ "$(head -c 21 "$F/$one")" = age-encryption.org/v1 ] || fail "not an age file"
no_plaintext; ok

name=bad_dumps_are_not_kept
size="$(docker exec "$PG" pg_dump -U postgres -d vocuc -Fc | wc -c)"
for cut in 0 500 $((size / 2)) $((size * 9 / 10)); do echo "$cut" > "$tmp/cut"; refused; done; rm "$tmp/cut"
docker stop -t 5 "$PG" > /dev/null; refused; docker start "$PG" > /dev/null; pg_ready; ok

name=stopped_run_leaves_nothing
for signal in TERM INT KILL; do
  before="$(files)"; echo 30 > "$tmp/slow"; rm -f "$tmp/dumping"
  # perl: an own process group, and SIGINT works again (a shell ignores it for a background job)
  perl -MPOSIX -e '$SIG{INT} = "DEFAULT"; setsid(); exec @ARGV' "$V" > "$tmp/out" 2>&1 & pid=$!
  wait_for_dump; no_plaintext; kill -"$signal" -- "-$pid"
  if wait "$pid" 2> /dev/null; then fail "exit 0 after $signal"; fi
  rm "$tmp/slow"; sleep 0.5; no_plaintext
  [ "$signal" = KILL ] || [ "$(files)" = "$before" ] || fail "files changed after $signal: $(files)"
done
sleep 1; good "$V"; if files | grep -vE '^vocuc-[0-9]{8}T[0-9]{6}Z\.dump\.age$'; then fail "leftovers of a killed run"; fi; ok

name=two_runs_at_once
sleep 1; echo 3 > "$tmp/slow"; rm -f "$tmp/dumping"; "$V" > /dev/null 2>&1 & pid=$!
wait_for_dump; rm "$tmp/slow"
run "$V" || true; wait "$pid" || fail "the first run was disturbed"
for f in $(files); do "$AGE" -d -i "$tmp/private" "$F/$f" 2> /dev/null | docker exec -i "$PG" pg_restore -f /dev/null || fail "$f is damaged"; done
no_plaintext; ok

name=keeps_the_14_newest
for i in $(seq 1 20); do cp "$F/$one" "$F/vocuc-$(day "$i")T193000Z.dump.age"; done; before="$(files)"
echo mine > "$F/notes.txt"; echo mine > "$F/vocuc-20200101T000000Z.dump.age.bak"
sleep 1; good "$V"
[ -f "$F/notes.txt" ] && [ -f "$F/vocuc-20200101T000000Z.dump.age.bak" ] || fail "it deleted a file of somebody else"
rm "$F/notes.txt" "$F/vocuc-20200101T000000Z.dump.age.bak"
new="$(files | tail -n 1)"; grep -qxF "$new" <<< "$before" && fail "the new one is gone" || true
[ "$(files)" = "$(printf '%s\n%s\n' "$before" "$new" | sort | tail -n 14)" ] || fail "kept: $(files)"; ok

# ---- ssh: the key may run `serve`, nothing else --------------------------------------------------
for k in host key other; do ssh-keygen -q -t ed25519 -N '' -f "$tmp/$k"; done
echo "restrict,command=\"env HOME=$HOME $V serve\" $(cat "$tmp/key.pub")" > "$tmp/authorized"
cat > "$tmp/sshd.conf" <<S
ListenAddress 127.0.0.1:$port
HostKey $tmp/host
PidFile $tmp/sshd.pid
AuthorizedKeysFile $tmp/authorized
StrictModes no
UsePAM no
PasswordAuthentication no
Subsystem sftp internal-sftp
S
"$(command -v sshd || echo /usr/sbin/sshd)" -f "$tmp/sshd.conf" -E "$tmp/sshd.log"
echo "[127.0.0.1]:$port $(cut -d' ' -f1,2 "$tmp/host.pub")" > "$tmp/known"
me="$(id -un)@127.0.0.1"; sshopt=(-i "$tmp/key" -o IdentitiesOnly=yes -o BatchMode=yes -o "UserKnownHostsFile=$tmp/known" -F /dev/null)
over() { ssh "${sshopt[@]}" -p "$port" "$me" "$@" < /dev/null 2> "$tmp/err"; }

name=serve_list_and_get
over list > "$tmp/list" || fail "list: $(cat "$tmp/err" "$tmp/sshd.log")"
for f in $(files); do echo "$f $(stat -c %s "$F/$f") $(sha256sum "$F/$f" | cut -d' ' -f1)"; done | cmp - "$tmp/list" || fail "$(cat "$tmp/list")"
newest="$(files | tail -n 1)"; over get "$newest" | cmp - "$F/$newest" || fail "get"
grep -qE "^[0-9TZ:-]+ $newest\$" "$B/fetched" || fail "fetched: $(cat "$B/fetched")"; ok

name=serve_gives_nothing_else
mkdir -p "$HOME/vocuc/prod"; echo "SECRET=top" > "$HOME/vocuc/prod/.env"; echo "SECRET=top" > "$F/secret.dump.age"
ln -s ../../prod/.env "$F/vocuc-20200102T000000Z.dump.age"; before="$(cat "$B/fetched")"
for c in "" "get" "get " "get ../../prod/.env" "get $HOME/vocuc/prod/.env" "get secret.dump.age" "get vocuc-20200102T000000Z.dump.age" \
  "get vocuc-20200103T000000Z.dump.age" "get $newest ../../prod/.env" "get $newest; cat ../../prod/.env" "get $newest"$'\n'"x" "get  $newest" "get ./$newest" \
  "get vocuc-*" 'get $(cat ../../prod/.env)' "list; id" "list x" "LIST" "status" "bash -i" "scp -f vocuc" "cat vocuc/prod/.env" "internal-sftp" $'list\nid'; do
  code=0; SSH_ORIGINAL_COMMAND="$c" "$V" serve > "$tmp/o" 2> "$tmp/out" || code=$?
  [ "$code" = 2 ] && [ ! -s "$tmp/o" ] || fail "[$c] gave exit $code: $(head -c 200 "$tmp/o")"
done
if env -u SSH_ORIGINAL_COMMAND "$V" serve > "$tmp/o" 2> "$tmp/out" < /dev/null || [ -s "$tmp/o" ]; then fail "without a command"; fi
over list > "$tmp/list"; if grep -qE 'secret|20200102' "$tmp/list"; then fail "the list shows a file that is no backup"; fi
[ "$(cat "$B/fetched")" = "$before" ] || fail "a refused request counts as collected"
if over > "$tmp/o" || [ -s "$tmp/o" ]; then fail "a login without a command: $(cat "$tmp/o")"; fi
if printf 'get %s %s\n' "$HOME/vocuc/prod/.env" "$tmp/stolen" | sftp -q "${sshopt[@]}" -P "$port" -b - "$me" > /dev/null 2>&1 || [ -e "$tmp/stolen" ]; then fail "file transfer"; fi
rm "$F/secret.dump.age" "$F/vocuc-20200102T000000Z.dump.age"; ok

# ---- the second machine -------------------------------------------------------------------------
fetch() { env VOCUC_FETCH_FROM="$me" VOCUC_FETCH_PORT="$port" VOCUC_FETCH_KEY="$tmp/key" VOCUC_FETCH_KNOWN_HOSTS="$tmp/known" VOCUC_FETCH_DIR="$T" "$backup/vocuc-fetch.sh"; }
stored() { find "$T" -mindepth 1 -printf '%f\n' | sort; }

name=full_cycle
rm -f "${F:?}"/*; good "$V"; good fetch; f="$(files)"; [ "$(stored)" = "$f" ] || fail "stored: $(stored)"
cmp "$T/$f" "$F/$f" && [ "$(stat -c %a "$T/$f")" = 400 ] || fail "file or mode"; no_plaintext
"$tmp/age/age-keygen" -o "$tmp/stranger" 2> /dev/null
if "$AGE" -d -i "$tmp/stranger" "$T/$f" > /dev/null 2>&1; then fail "another key opens it"; fi
sql "create database empty"; "$AGE" -d -i "$tmp/private" "$T/$f" > "$tmp/plain.dump"
docker exec -i "$PG" pg_restore -U postgres -d empty --clean --if-exists --exit-on-error --single-transaction < "$tmp/plain.dump" || fail "restore"
rm "$tmp/plain.dump"; [ "$(sum)" = "$(sum empty)" ] && [ "$(sum | cut -d' ' -f1)" = 3000 ] || fail "$(sum) / $(sum empty)"
good "$V" status; ok

name=collects_once
lines="$(wc -l < "$B/fetched")"; good fetch; [ "$(wc -l < "$B/fetched")" = "$lines" ] || fail "it was collected twice"; ok

name=status_notices_silence
sed -i "s/^[^ ]*/$(date -u -d '49 hours ago' +%Y-%m-%dT%H:%M:%SZ)/" "$B/fetched"; bad "$V" status
rm -f "${T:?}"/*; good fetch; good "$V" status
mv "$F/$f" "$F/vocuc-$(date -u -d '27 hours ago' +%Y%m%dT%H%M%SZ).dump.age"; bad "$V" status; ok

name=ssh_is_strict
rm -f "${F:?}"/* "${T:?}"/*; good "$V"
cp "$tmp/known" "$tmp/known.good"; echo "[127.0.0.1]:$port $(cut -d' ' -f1,2 "$tmp/other.pub")" > "$tmp/known"; bad fetch; [ -z "$(stored)" ] || fail "another host key"
: > "$tmp/known"; bad fetch; [ -z "$(stored)" ] && [ ! -s "$tmp/known" ] || fail "it trusted an unknown host"; cp "$tmp/known.good" "$tmp/known"
cp "$tmp/key" "$tmp/key.good"; cp "$tmp/other" "$tmp/key"; bad fetch; [ -z "$(stored)" ] || fail "another key"; cp "$tmp/key.good" "$tmp/key"
good fetch; [ "$(stored | wc -l)" = 1 ] || fail "$(stored)"; ok

# From here on the server is hostile: a fake ssh answers with $tmp/evil/list and $tmp/evil/<name>.
mkdir "$tmp/evil" "$tmp/fake"
cat > "$tmp/fake/ssh" <<S
#!/usr/bin/env bash
printf '%s\n' "\$*" >> "$tmp/evil/calls"
last="\${*: -1}"; case "\$last" in list|"get "*) ;; *) [ "\${*: -2:1}" != get ] || last="get \$last" ;; esac
case "\$last" in
  list) if [ -f "$tmp/evil/endless-list" ]; then yes "vocuc-20200101T000000Z.dump.age 1 x"; else cat "$tmp/evil/list"; fi ;;
  "get "*) f="$tmp/evil/\${last#get }"; if [ -f "\$f.endless" ]; then cat "\$f"; exec cat /dev/zero; fi; cat "\$f" ;;
  *) exit 2 ;;
esac
S
chmod 755 "$tmp/fake/ssh"
evil() { timeout 60 env PATH="$tmp/fake:$PATH" VOCUC_FETCH_FROM="$me" VOCUC_FETCH_PORT="$port" VOCUC_FETCH_KEY="$tmp/key" VOCUC_FETCH_KNOWN_HOSTS="$tmp/known" VOCUC_FETCH_DIR="$T" "$backup/vocuc-fetch.sh"; }
line() { echo "$1 $(stat -c %s "$tmp/evil/$1") $(sha256sum "$tmp/evil/$1" | cut -d' ' -f1)" >> "$tmp/evil/list"; }
offer() { printf 'age-encryption.org/v1\n%s' "${2:-$1}" > "$tmp/evil/$1"; line "$1"; }
reset() { rm -rf "${tmp:?}/evil"; mkdir "$tmp/evil"; : > "$tmp/evil/list"; chmod -R u+w "$T"; rm -rf "${T:?}"; mkdir "$T"; }
n() { echo "vocuc-$(day "$1")T${2:-193000}Z.dump.age"; }

name=ssh_options
reset; offer "$(n 0 000000)"; good evil
for o in BatchMode=yes StrictHostKeyChecking=yes IdentitiesOnly=yes ConnectTimeout= ServerAliveInterval= "UserKnownHostsFile=$tmp/known"; do if grep -vqF -- "$o" "$tmp/evil/calls"; then fail "ssh without $o"; fi; done; ok

name=bad_files_are_not_stored
for case in longer cut other plain huge endless tomorrow far no_date; do   # each one alone gives an error, next to a good file
  reset; offer "$(n 0 000000)"; x="$(n 2)"
  case $case in
    longer) offer "$x"; printf x >> "$tmp/evil/$x" ;;
    cut) offer "$x"; truncate -s -1 "$tmp/evil/$x" ;;
    other) offer "$x"; sed -i 's/vocuc-/vocuk-/' "$tmp/evil/$x" ;;
    plain) printf 'PGDMP not encrypted' > "$tmp/evil/$x"; line "$x" ;;
    huge) echo "$x 999999999999999 $(printf '%064d' 0)" >> "$tmp/evil/list"; echo x > "$tmp/evil/$x" ;;
    endless) offer "$x"; touch "$tmp/evil/$x.endless" ;;
    tomorrow) offer "$(n -1)" ;;
    far) offer "$(n -400)" ;;
    no_date) offer "vocuc-20261332T256199Z.dump.age" ;;
  esac
  bad evil; [ "$(stored)" = "$(n 0 000000)" ] || fail "$case, stored: $(stored)"
done
reset
for l in "../../x 1 a" "/etc/passwd 1 a" "$(n 8) -5 a" "$(n 8) 08 a" "$(n 8) 1e3 a" "$(n 8)" "" "\$(touch $tmp/evil/hit) 1 a" "x[\$(touch $tmp/evil/hit)] 1 a" "$(n 8) x[\$(touch $tmp/evil/hit)] a" "-oProxyCommand=x 1 a" "$(n 8) 5 zz" "$(n 8)/../y 5 a"; do echo "$l" >> "$tmp/evil/list"; done
offer "$(n 1)"; bad evil; [ "$(stored)" = "$(n 1)" ] || fail "stored: $(stored)"; [ ! -e "$tmp/evil/hit" ] || fail "it ran text from the server"; ok

name=one_file_a_day_never_replaced
reset; offer "$(n 1 100000)" first; good evil; : > "$tmp/evil/list"
offer "$(n 1 100000)" SECOND; offer "$(n 1 110000)" another; offer "$(n 14)"; offer "$(n 300)"; offer "$(n 13)" old; offer "$(n 0 000000)" today; good evil
[ "$(tail -n 1 "$T/$(n 1 100000)")" = first ] || fail "a stored file was replaced"
[ "$(stored)" = "$(printf '%s\n' "$(n 13)" "$(n 1 100000)" "$(n 0 000000)")" ] || fail "$(stored)"; ok

name=endless_list
reset; touch "$tmp/evil/endless-list"; s=$SECONDS; bad evil; [ $((SECONDS - s)) -lt 50 ] && [ -z "$(stored)" ] || fail "took $((SECONDS - s)) s"; ok

name=silence_is_an_error
reset; offer "$(n 3)"; bad evil; [ "$(stored)" = "$(n 3)" ] || fail "$(stored)"; grep -q 48 "$tmp/out" || fail "the reason is not named"
reset; bad evil; ok

name=thins_out_like_the_reference
cat > "$tmp/keep.py" <<'P'
import datetime as d, re, sys
today = d.datetime.now(d.timezone.utc).date()
names = sorted(l.strip() for l in sys.stdin if re.fullmatch(r"vocuc-\d{8}T\d{6}Z\.dump\.age", l.strip()))
day = lambda n: d.date(int(n[6:10]), int(n[10:12]), int(n[12:14]))
monday = lambda x: x - d.timedelta(x.weekday())
month = lambda x: x.year * 12 + x.month
keep, weeks, months = set(), set(), set()
for n in names:
    x = day(n)
    if (today - x).days < 14: keep.add(n)
    if (monday(today) - monday(x)).days < 56 and monday(x) not in weeks: weeks.add(monday(x)); keep.add(n)
    if month(today) - month(x) < 12 and month(x) not in months: months.add(month(x)); keep.add(n)
print("\n".join(sorted(keep)))
P
for gaps in no yes; do
  reset; for i in $(seq 1 430); do if [ $gaps = no ] || [ $((RANDOM % 3)) = 0 ]; then echo old > "$T/$(n "$i")"; fi; done; chmod 400 "$T"/*
  echo mine > "$T/notes.txt"; all="$(stored)"
  run evil || true; [ "$(stored)" = "$all" ] || fail "it deleted without a new file"
  offer "$(n 0 000000)"; good evil
  [ "$(stored | grep -v notes.txt)" = "$({ grep -v notes.txt <<< "$all"; n 0 000000; } | python3 "$tmp/keep.py")" ] || fail "kept: $(stored | tr '\n' ' ')"
  [ -f "$T/notes.txt" ] || fail "it deleted a file of somebody else"
done; ok
echo "all backup tests passed"
