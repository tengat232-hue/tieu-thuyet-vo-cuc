#!/usr/bin/env bash
# OP-01, part 2: hourly backups for real. PostgreSQL 18 from the compose file, age, sshd, three servers one after
# the other and one second machine. A server is destroyed while somebody writes; the next one is restored only
# from what the second machine holds. PROTECTED (ADR-048): a module branch must not change it. Needs Docker, sshd.
# shellcheck disable=SC2015,SC2016  # `fail` ends the script; the fakes expand their variables themselves
set -euo pipefail
cd "$(dirname "$0")/../.."
repo="$PWD"; backup="$repo/deploy/backup"; old="$repo/scripts/tests/before-op-01"
tmp="$(mktemp -d)"; PG=vocuc-postgres-1; name=start; port=$((20000 + RANDOM % 10000)); T="$tmp/second"; ARCHIVE=/var/lib/postgresql/archive
MARK="Đoạn văn bí mật của truyện"; REAL_HOME="$HOME"
cleanup() {
  [ ! -f "$tmp/sshd.pid" ] || kill "$(cat "$tmp/sshd.pid")" 2> /dev/null || true
  docker compose -p vocuc --project-directory "$repo/deploy" -f "$repo/deploy/compose.yml" --env-file "$tmp/env" down -v > /dev/null 2>&1 || true
  chmod -R u+rwX "${tmp:?}"; rm -rf "${tmp:?}"
}
fail() { echo "FAIL $name: $*" >&2; tail -n 30 "$tmp/out" >&2 2> /dev/null || true; docker logs --tail 40 "$PG" >&2 2>&1 || true; exit 1; }
ok() { echo "ok   $name (${SECONDS} s)"; }
if docker inspect "$PG" > /dev/null 2>&1; then echo "a container $PG exists: this is not a test machine" >&2; exit 1; fi
trap cleanup EXIT
run() { "$@" > "$tmp/out" 2>&1; }
good() { run "$@" || fail "exit $? from: $*"; }
bad() { if run "$@"; then fail "exit 0 from: $*"; fi; }

# ---- the tools ------------------------------------------------------------------------------------
case "$(uname -m)" in
  x86_64)  arch=amd64; hash=63d2f666efd5456eff86c956449ecb322f2b6eb6c5a5af4714ebb318650867cd ;;
  aarch64) arch=arm64; hash=2d6f8a8c3eb30f365103993601a71fce71e57eeccf6a4c43c42192f899eab436 ;;
esac
curl -fsSL --retry 5 -o "$tmp/age.tgz" "https://github.com/FiloSottile/age/releases/download/v1.4.0/age-v1.4.0-linux-$arch.tar.gz"
echo "$hash  $tmp/age.tgz" | sha256sum -c --quiet -
tar xzf "$tmp/age.tgz" -C "$tmp"; "$tmp/age/age-keygen" -o "$tmp/private" 2> /dev/null; "$tmp/age/age-keygen" -o "$tmp/stranger" 2> /dev/null
mkdir -p "$T" "$tmp/bin" "$tmp/tmp"; export TMPDIR="$tmp/tmp"
# The real server has no zstd, and a coder's machine may have one: compress inside the container.
printf '#!/usr/bin/env bash\necho "zstd: not installed on the server" >&2; exit 127\n' > "$tmp/bin/zstd"
printf '#!/usr/bin/env bash\necho "$*" >> "%s"\n' "$tmp/systemctl" > "$tmp/bin/systemctl"; : > "$tmp/systemctl"
# Docker, but the base backup can be made slow: $tmp/slow holds the seconds.
cat > "$tmp/vdocker" <<S
#!/usr/bin/env bash
case " \$* " in *pg_basebackup*) if [ -f "$tmp/slow" ]; then touch "$tmp/working"; sleep "\$(cat "$tmp/slow")"; fi ;; esac
HOME="$REAL_HOME" exec docker "\$@"
S
chmod 755 "$tmp/bin/"* "$tmp/vdocker"; export VOCUC_VDOCKER="$tmp/vdocker" PATH="$tmp/bin:$PATH"

new_env() {  # every server has passwords of its own
  { for v in VOCUC_PG_SUPERUSER_PASSWORD VOCUC_MIGRATOR_PASSWORD VOCUC_APP_PASSWORD VOCUC_READONLY_PASSWORD VOCUC_REVALIDATE_SECRET; do echo "$v=$(openssl rand -hex 16)"; done
    printf 'VOCUC_API_IMAGE=x\nVOCUC_WEB_IMAGE=x\nVOCUC_PUBLIC_ORIGIN=https://site.example\n'; } > "$tmp/env"
}
password() { sed -n "s/^VOCUC_$1_PASSWORD=//p" "$tmp/env"; }
up() {  # up FOLDER: only the database of the compose file
  HOME="$REAL_HOME" docker compose -p vocuc --project-directory "$1" -f "$1/compose.yml" --env-file "$tmp/env" up -d postgres > "$tmp/out" 2>&1 || fail "docker compose up"
  ready
}
ready() { for _ in $(seq 120); do docker exec "$PG" pg_isready -q -h 127.0.0.1 -U postgres -d vocuc 2> /dev/null && return; sleep 0.5; done; fail "PostgreSQL does not start"; }
sql() { docker exec -i "$PG" psql -v ON_ERROR_STOP=1 -U postgres -d vocuc -qAtc "$1"; }
until_true() { for _ in $(seq 120); do [ "$(sql "$2")" = t ] && return; sleep 0.25; done; fail "$1"; }
sums() { sql "select count(*) || ' ' || md5(string_agg(title || content, '|' order by id)) from catalog.chapters where id <= 1000"; }
server() {  # server N: an empty home of the deploy user, with the program, age and the public key
  export HOME="$tmp/server$1"; B="$HOME/vocuc/backup"; F="$B/pitr"; V="$HOME/vocuc/bin/vocuc-backup"
  install -d -m 700 "$HOME" "$B"; : > "$tmp/systemctl"
  good "$backup/install.sh"
  if grep -qE '(^| )(enable|start|restart|--now)( |$)' "$tmp/systemctl"; then fail "install.sh started or enabled something"; fi
  install -m 700 "$tmp/age/age" "$HOME/vocuc/bin/age"; sed -n 's/^# public key: //p' "$tmp/private" > "$B/recipient"
}
files() { { find "$1" -mindepth 1 -maxdepth 1 -printf '%f\n' 2> /dev/null || true; } | sort; }
no_plaintext() { if grep -rlaE "$MARK|PGDMP" "$HOME" "$T" "$tmp/tmp" 2> /dev/null > "$tmp/found"; then fail "unencrypted: $(cat "$tmp/found")"; fi; }
write_all_the_time() {  # one chapter after the other, until the machine is gone
  docker exec -d "$PG" psql -U postgres -d vocuc -c "do \$\$ begin loop
    insert into catalog.chapters (title, content) values ('Chương mới', '$MARK' || clock_timestamp()); commit; perform pg_sleep(0.02); end loop; end \$\$"
  until_true "nobody writes" "select max(id) > $1 from catalog.chapters"
}
seal() {  # -> SEGMENT, LAST: everything up to chapter LAST is in SEGMENT, and PostgreSQL has archived it (in production after 10 minutes)
  LAST="$(sql "select max(id) from catalog.chapters")"; SEGMENT="$(sql "select pg_walfile_name(pg_switch_wal())")"
  until_true "$SEGMENT is never archived" "select coalesce(right(last_archived_wal, 16) >= right('$SEGMENT', 16) and last_archived_wal ~ '^[0-9A-F]{24}\$', false) from pg_stat_archiver"
}
waiting() { docker exec "$PG" ls "$ARCHIVE"; }

# ---- server 1: a database from before this module -------------------------------------------------------
name=an_existing_database
new_env; up "$old"
sql "create schema catalog; create schema identity;
     create table catalog.chapters (id bigint generated always as identity primary key, title text not null, content text not null);
     create table identity.users (id int primary key, handle text not null); insert into identity.users values (1, 'lan'), (2, 'mai');
     insert into catalog.chapters (title, content) select 'Chương ' || n, '$MARK ' || n || repeat(md5(n::text), 30) from generate_series(1, 1000) n"
SUMS="$(sums)"; up "$repo/deploy"; server 1
[ "$(sums)" = "$SUMS" ] || fail "the data is gone"
[ "$(sql "select current_setting('archive_mode') || current_setting('wal_level')")" = onreplica ] || fail "PostgreSQL does not archive"
[ "$(sql "select setting::int between 60 and 600 from pg_settings where name = 'archive_timeout'")" = t ] || fail "archive_timeout: $(sql 'show archive_timeout')"
SYS="$(sql "select system_identifier from pg_control_system()")"; bad "$V" wal-status; ok

name=timers
every() {  # every UNIT SECONDS: it runs at least so often, also after a pause
  local t a b
  [ -f "$backup/$1.service" ] && [ -f "$backup/$1.timer" ] || fail "no unit $1"
  t="$(sed -n 's/^OnCalendar=//p' "$backup/$1.timer")"; run env TZ=UTC systemd-analyze calendar --iterations=2 "$t" || fail "$1: OnCalendar=$t"
  a="$(sed -n 's/^ *Next elapse: //p' "$tmp/out")"; b="$(sed -n 's/^ *Iter[a-z.]* #2: //p' "$tmp/out")"
  [ $(($(date -u -d "$b" +%s) - $(date -u -d "$a" +%s))) -le "$2" ] || fail "$1 runs too rarely: $t"
}
every vocuc-backup-wal 60; every vocuc-backup-base 86400; every vocuc-fetch-wal 300
for u in vocuc-backup-wal vocuc-backup-base; do for x in service timer; do [ -f "$HOME/.config/systemd/user/$u.$x" ] || fail "$u.$x is not installed"; done; done
for u in vocuc-backup-base vocuc-fetch-wal; do grep -q '^Persistent=true' "$backup/$u.timer" || fail "$u: a missed run is not made up for"; done
for line in '^ProtectSystem=strict' '^NoNewPrivileges=yes' '^User=[a-z]'; do grep -qE "$line" "$backup/vocuc-fetch-wal.service" || fail "vocuc-fetch-wal.service: no $line"; done
for text in restore.sh --until 'vocuc-backup base' 'vocuc-backup wal' 'vocuc-fetch wal' VOCUC_RESTORE_KEY; do grep -qF -- "$text" "$backup/README.md" || fail "README: no $text"; done; ok

name=archive_command_never_replaces
command="$(sql 'show archive_command')"; probe=0000000900000000000000F0   # a segment that this database will never make
archive() { local c="${command//%p//tmp/$1}"; docker exec -u 999 -w /var/lib/postgresql "$PG" sh -c "${c//%f/$probe}" > "$tmp/out" 2>&1; }
docker exec -u 999 "$PG" sh -c 'echo one > /tmp/one; echo two > /tmp/two'
archive one || fail "the first copy"; archive one || fail "the same file again must succeed, or PostgreSQL waits for ever after a crash"
if archive two; then fail "it says that a file with other content is archived"; fi
[ "$(docker exec "$PG" cat "$ARCHIVE/$probe")" = one ] || fail "it replaced an archived file"
docker exec "$PG" rm "$ARCHIVE/$probe"; ok

# ---- base and WAL ------------------------------------------------------------------------------------------
name=base
write_all_the_time 1000
echo 6 > "$tmp/slow"; rm -f "$tmp/working"; "$V" base > "$tmp/base.out" 2>&1 & pid=$!
for _ in $(seq 100); do [ -f "$tmp/working" ] && break; sleep 0.1; done
seal; exec 8> "$B/.lock"; flock 8    # the daily dump of M0-36 works too
timeout 5 "$V" wal > "$tmp/out" 2>&1 || fail "vocuc-backup wal, while a base and a dump are made: without it the loss is hours"
flock -u 8; [ -f "$F/wal-$SYS-$SEGMENT.zst.age" ] || fail "no wal-$SYS-$SEGMENT.zst.age: $(files "$F")"
wait "$pid" || { cp "$tmp/base.out" "$tmp/out"; fail "vocuc-backup base"; }; rm "$tmp/slow"
base="$(files "$F" | grep '^base-')"
[[ "$base" =~ ^base-$SYS-[0-9]{8}T[0-9]{6}Z-[0-9A-F]{24}\.tar\.zst\.age$ ]] || fail "base: $base"
[ "$(sql "select rolcanlogin and rolreplication and not (rolsuper or rolcreaterole or rolcreatedb or rolbypassrls) and rolpassword is null
  and not exists (select from pg_auth_members where member = r.oid) from pg_authid r where rolname = 'vocuc_backup'")" = t ] || fail "the role vocuc_backup"
if docker exec "$PG" sh -c 'psql -w "host=$(hostname -i | cut -d" " -f1) user=vocuc_backup dbname=postgres" -c "select 1"' > /dev/null 2>&1; then fail "vocuc_backup can log in over the network"; fi
[ "$(sql 'select count(*) from pg_replication_slots')" = 0 ] || fail "a replication slot: it fills the disk when nobody reads it"
no_plaintext; ok

name=nothing_is_deleted_before_it_is_encrypted
seal; mv "$HOME/vocuc/bin/age" "$tmp/age.good"
for broken in 'exit 1' 'head -c 3000; exit 1' 'cat > /dev/null'; do   # the last one says that all is well
  printf '#!/usr/bin/env bash\n%s\n' "$broken" > "$HOME/vocuc/bin/age"; chmod 700 "$HOME/vocuc/bin/age"; bad "$V" wal
  waiting | grep -qx "$SEGMENT" || fail "the readable copy of $SEGMENT is gone"
  if files "$F" | grep -q "$SEGMENT"; then fail "a broken file counts as a backup"; fi
done
mv "$tmp/age.good" "$HOME/vocuc/bin/age"; good "$V" wal
if waiting | grep -qx "$SEGMENT"; then fail "the readable copy stays for ever"; fi
for f in $(files "$F"); do
  [[ "$f" =~ ^(base-$SYS-[0-9TZ]+-[0-9A-F]{24}\.tar|wal-$SYS-[0-9A-F]{24}|wal-$SYS-[0-9A-F]{8}\.history)\.zst\.age$ ]] || fail "name $f"
  [ "$(stat -c %a "$F/$f") $(head -c 21 "$F/$f")" = "600 age-encryption.org/v1" ] || fail "$f: mode or content"
done
no_plaintext; ok

name=an_hour_without_archive_loses_nothing
docker exec "$PG" chmod 000 "$ARCHIVE"; failed="$(sql 'select failed_count from pg_stat_archiver')"
sql 'select pg_switch_wal()' > /dev/null; until_true "archiving still works?" "select failed_count > $failed from pg_stat_archiver"
docker exec "$PG" chmod 700 "$ARCHIVE"; sleep 0.2; seal; good "$V" wal; ok

name=the_server_keeps_three_days
cp "$F/$base" "$tmp/keep"; first="$(files "$F" | grep '^wal-' | head -n 1)"; second="$(files "$F" | grep '^wal-' | sed -n 2p)"
cp -p "$F/$first" "$F/$second" "$tmp/"; touch -d '73 hours ago' "$F/$first" "$F/$base"; touch -d '71 hours ago' "$F/$second"; echo mine > "$F/notes.txt"; touch -d '900 hours ago' "$F/notes.txt"
good "$V" wal
[ ! -e "$F/$first" ] && [ -e "$F/$second" ] || fail "kept: $(files "$F")"
[ -e "$F/$base" ] || fail "the only base is deleted"; [ -e "$F/notes.txt" ] || fail "it deleted a file of somebody else"
rm "$F/notes.txt"; cp -p "$tmp/$first" "$tmp/$second" "$F/"; touch "$F/$base"; ok

# ---- the second machine --------------------------------------------------------------------------------------
name=serve
for k in host key; do ssh-keygen -q -t ed25519 -N '' -f "$tmp/$k"; done
authorize() { echo "restrict,command=\"env HOME=$HOME $V serve\" $(cat "$tmp/key.pub")" > "$tmp/authorized"; }; authorize
printf '%s\n' "ListenAddress 127.0.0.1:$port" "HostKey $tmp/host" "PidFile $tmp/sshd.pid" "AuthorizedKeysFile $tmp/authorized" 'StrictModes no' 'UsePAM no' 'PasswordAuthentication no' > "$tmp/sshd.conf"
"$(command -v sshd || echo /usr/sbin/sshd)" -f "$tmp/sshd.conf" -E "$tmp/sshd.log"
echo "[127.0.0.1]:$port $(cut -d' ' -f1,2 "$tmp/host.pub")" > "$tmp/known"; me="$(id -un)@127.0.0.1"
ask() { SSH_ORIGINAL_COMMAND="$1" "$V" serve 2> "$tmp/out"; }
[ -z "$(ask list)" ] || fail "list shows more than the daily dumps: an older vocuc-fetch reports an error then"
for f in $(files "$F"); do echo "$f $(stat -c %s "$F/$f") $(sha256sum "$F/$f" | cut -d' ' -f1)"; done > "$tmp/want"
ask list-wal | sort | cmp - "$tmp/want" || fail "list-wal: $(ask list-wal | head -n 3)"
ask "get $first" | cmp - "$F/$first" || fail "get"
mkdir -p "$HOME/vocuc/prod"; echo SECRET=top > "$HOME/vocuc/prod/.env"; ln -s ../../prod/.env "$F/wal-$SYS-000000010000000000000099.zst.age"
for c in "list-wal x" "rm $first" "delete $first" "put $first" "get" "get ../pitr/$first" "get wal-$SYS-000000010000000000000099.zst.age" "get $first $second" "get $first;id" "get wal-*" 'get $(id)' $'list-wal\nid' "base" "wal"; do
  code=0; ask "$c" > "$tmp/o" || code=$?; [ "$code" = 2 ] && [ ! -s "$tmp/o" ] || fail "[$c] gave exit $code: $(head -c 200 "$tmp/o")"
done
if ask list-wal | grep -q 000000010000000000000099; then fail "a link is listed"; fi
rm "$F/wal-$SYS-000000010000000000000099.zst.age"; ok

name=fetch
fetch() { env PATH="${FAKE:-}$PATH" VOCUC_FETCH_FROM="$me" VOCUC_FETCH_PORT="$port" VOCUC_FETCH_KEY="$tmp/key" VOCUC_FETCH_KNOWN_HOSTS="$tmp/known" VOCUC_FETCH_DIR="${1:-$T}" "$backup/vocuc-fetch.sh" wal; }
good fetch; [ "$(files "$T/pitr")" = "$(files "$F")" ] || fail "stored: $(files "$T/pitr")"
for f in $(files "$F"); do cmp "$T/pitr/$f" "$F/$f" && [ "$(stat -c %a "$T/pitr/$f")" = 400 ] || fail "$f"; done
good "$V" wal-status
seal; good "$V" wal; good fetch; [ -f "$T/pitr/wal-$SYS-$SEGMENT.zst.age" ] || fail "the next segment is not collected"; no_plaintext
# The mistake that --until takes back, and one more segment after it.
UNTIL="$(date -u +%Y-%m-%dT%H:%M:%SZ)"; THEN="$(sql 'select max(id) from catalog.chapters')"; EARLIER=$((LAST - 150)); sleep 2.1
sql "delete from catalog.chapters where id <= 500; delete from identity.users where handle = 'lan'"
seal; good "$V" wal; good fetch; ok

# ---- the machine is gone -------------------------------------------------------------------------------------
# From here on nothing of server 1 exists but what the second machine holds.
gone() { docker kill "$PG" > /dev/null; HOME="$REAL_HOME" docker compose -p vocuc --project-directory "$repo/deploy" -f "$repo/deploy/compose.yml" --env-file "$tmp/env" down -v > "$tmp/out" 2>&1 || fail "down"; chmod -R u+rwX "$HOME"; rm -rf "${HOME:?}"; }
new_server() {  # the written steps: a new server with an empty site, then the folder of the second machine
  new_env; up "$repo/deploy"; server "$1"; sql "create table public.of_the_new_server (id int)"; sql 'select pg_switch_wal()' > /dev/null
  R="$HOME/pitr"; cp -r "$T/pitr" "$R"; chmod -R u+w "$R"; authorize
}
restore() { timeout 300 env VOCUC_RESTORE_KEY="${KEY:-$tmp/private}" "$backup/restore.sh" "$@"; }
refuses() {  # refuses WHAT TEXT ARGUMENTS...: it says what is wrong, and the database runs on as it was
  local what="$1" text="$2"; shift 2
  bad restore "$@"; grep -qF -- "$text" "$tmp/out" || fail "$what: the message does not name $text"
  [ "$(sql "select to_regclass('public.of_the_new_server') is not null and to_regclass('catalog.chapters') is null")" = t ] || fail "$what: the database is not as before"
}
restored() {  # the state after every good restore
  [ "$(sql "select pg_is_in_recovery()")" = f ] || fail "it still waits in recovery"
  [ "$(sql "select to_regclass('public.of_the_new_server') is null")" = t ] || fail "the old content is still there"
  [ "$(sql "select system_identifier from pg_control_system()")" = "$SYS" ] || fail "another database"
  docker exec "$PG" sh -c 'PGPASSWORD="$1" psql -qAt "host=$(hostname -i | cut -d" " -f1) user=vocuc_app dbname=vocuc" -c "select 1"' - "$(password APP)" > "$tmp/out" 2>&1 \
    || fail "the site cannot log in: the passwords are still those of the old server"
  grep -qi 'accounts deleted after' <<< "$SAID" || fail "nothing about accounts that were deleted since: $SAID"
  no_plaintext
}

name=server_2_refuses
gone; new_server 2; end="$R/wal-$SYS-$SEGMENT.zst.age"; middle="$(files "$R" | grep '^wal-' | sort | tail -n 2 | head -n 1)"
KEY="$tmp/stranger" refuses "another key" "key" "$R"
KEY="$tmp/nothing" refuses "no key" "$tmp/nothing" "$R"
refuses "a time without a base" "2020-01-01T00:00:00Z" "$R" --until 2020-01-01T00:00:00Z
refuses "no time" "tomorrow" "$R" --until tomorrow
for f in "$middle" "$base"; do
  cp "$R/$f" "$tmp/whole"; printf 'X' | dd of="$R/$f" bs=1 seek=$(($(stat -c %s "$R/$f") / 2)) conv=notrunc status=none
  if cmp -s "$R/$f" "$tmp/whole"; then printf 'Y' | dd of="$R/$f" bs=1 seek=$(($(stat -c %s "$R/$f") / 2)) conv=notrunc status=none; fi
  refuses "a damaged file" "$f" "$R"; cp "$tmp/whole" "$R/$f"
done
mv "$R/$middle" "$tmp/missing"; segment="${middle#wal-"$SYS"-}"; refuses "a missing file" "${segment%%.*}" "$R"; mv "$tmp/missing" "$R/$middle"
mv "$end" "$tmp/x"; mv "$R/$middle" "$end"; mv "$tmp/x" "$R/$middle"; refuses "two files exchanged" ".zst.age" "$R"
mv "$end" "$tmp/x"; mv "$R/$middle" "$end"; mv "$tmp/x" "$R/$middle"
"$tmp/age/age" -d -i "$tmp/private" "$end" > "$tmp/x"; cp "$end" "$tmp/whole"; cp "$tmp/x" "$end"; refuses "a file without encryption" "${end##*/}" "$R"; cp "$tmp/whole" "$end"; ok

name=server_2_until_before_the_mistake
begin=$SECONDS; good restore "$R" --until "$UNTIL"; SAID="$(cat "$tmp/out")"; echo "     restored in $((SECONDS - begin)) s"
[ "$(sums)" = "$SUMS" ] && [ "$(sql "select count(*) from identity.users")" = 2 ] || fail "what was deleted after $UNTIL is not back"
[ "$(sql "select max(id) between $EARLIER and $THEN + 100 from catalog.chapters")" = t ] || fail "restored up to $(sql 'select max(id) from catalog.chapters'), not to $UNTIL ($THEN)"
[ "$(sql "select count(*) = max(id) from catalog.chapters")" = t ] || fail "chapters are missing in between"
[ "$(sql "select count(*) from pg_settings where name = 'recovery_target_time' and setting <> ''")" = 0 ] || fail "recovery_target_time stays set"
restored; ok

# The restored server makes backups again, into the same folder, and is destroyed too. Its first segment began on the
# old timeline, and the segments of server 1 after UNTIL lie in the same folder.
name=server_2_makes_backups
good "$V" base; write_all_the_time "$(sql 'select max(id) from catalog.chapters')"; seal; COUNT="$(sql "select count(*) from catalog.chapters where id <= $LAST")"
good "$V" wal; good fetch; [ -f "$T/pitr/wal-$SYS-$SEGMENT.zst.age" ] || fail "after a restore nothing is archived or collected any more"
[ "$(files "$T/pitr" | grep -c '^wal-.*\.history')" = 1 ] || fail "the history of the new timeline is missing: later servers cannot follow it"; ok

name=server_3_restored_completely
gone; new_server 3; good restore "$R"; SAID="$(cat "$tmp/out")"
[ "$(sums)" = "$SUMS" ] || fail "the 1,000 chapters: $(sums)"
[ "$(sql "select count(*) from catalog.chapters where id <= $LAST")" = "$COUNT" ] || fail "collected up to chapter $LAST, restored up to $(sql 'select max(id) from catalog.chapters')"
restored
sql "insert into catalog.chapters (title, content) values ('x', 'x')"; seal; good "$V" wal; good "$V" base; good fetch; ok

# ---- a hostile server, and what is kept ------------------------------------------------------------------------------
E="$tmp/evil"; H="$tmp/hoard"; mkdir "$tmp/fake"
cat > "$tmp/fake/ssh" <<S
#!/usr/bin/env bash
last="\${*: -1}"
case "\$last" in list-wal) cat "$E/list" ;; "get "*) cat "$E/\${last#get }" ;; *) exit 2 ;; esac
S
chmod 755 "$tmp/fake/ssh"; FAKE="$tmp/fake:"
reset() { chmod -R u+rwX "$H" 2> /dev/null || true; rm -rf "${E:?}" "${H:?}"; mkdir -p "$E" "$H/pitr"; : > "$E/list"; }
offer() { printf 'age-encryption.org/v1\n%s' "${2:-$1}" > "$E/$1"; echo "$1 $(stat -c %s "$E/$1") $(sha256sum "$E/$1" | cut -d' ' -f1)" >> "$E/list"; }
b() { echo "base-7-$(date -u -d "$1 days ago" +%Y%m%d)T${3:-000000}Z-$2.tar.zst.age"; }   # b DAYS_AGO SEGMENT [TIME]
w() { echo "wal-7-$1.zst.age"; }
seg() { printf '%s%08X%08X' "${2:-00000001}" $(($1 / 256)) $(($1 % 256)); }

name=gaps_are_named
reset; offer "$(b 0 "$(seg 254)")"; for n in 254 255 256 257; do offer "$(w "$(seg $n)")"; done; good fetch "$H"
reset; offer "$(b 0 "$(seg 254)")"; for n in 254 256 257; do offer "$(w "$(seg $n)")"; done; bad fetch "$H"
grep -q "$(seg 255)" "$tmp/out" || fail "the missing segment $(seg 255) is not named"; [ "$(files "$H/pitr" | wc -l)" = 4 ] || fail "the good files are not stored"
reset; offer "$(b 0 "$(seg 9)")"; for n in 9 10; do offer "$(w "$(seg $n)")"; done; offer "$(w "$(seg 10 00000002)")"; offer "$(w "$(seg 11 00000002)")"; offer "wal-7-00000002.history.zst.age"; good fetch "$H"; ok

name=a_hostile_server
reset; offer "$(b 1 "$(seg 5)")" first; offer "$(w "$(seg 5)")" first; good fetch "$H"; all="$(files "$H/pitr")"
: > "$E/list"; run fetch "$H" || true; [ "$(files "$H/pitr")" = "$all" ] || fail "an empty list deletes: $(files "$H/pitr")"
offer "$(w "$(seg 5)")" SECOND; bad fetch "$H"; [ "$(tail -n 1 "$H/pitr/$(w "$(seg 5)")")" = first ] || fail "a stored file was replaced"
for x in "$(b -1 "$(seg 6)")" "base-7-20261332T256199Z-$(seg 6).tar.zst.age" "../$(w "$(seg 6)")" "wal-7-$(seg 6).zst.age;id" "wal-7-\$(id).zst.age"; do
  : > "$E/list"; offer "$x"; bad fetch "$H"   # a good file but for its name
  [ "$(files "$H/pitr")" = "$all" ] && [ "$(files "$H")" = pitr ] || fail "[$x], stored: $(files "$H/pitr") $(files "$H")"
done
: > "$E/list"; offer "$(b 1 "$(seg 5)" 120000)" another; run fetch "$H" || true; [ "$(files "$H/pitr")" = "$all" ] || fail "two bases of one day: fake ones push out the good ones"
for x in cut plain; do
  : > "$E/list"; f="$(w "$(seg 6)")"; offer "$f"
  if [ $x = cut ]; then truncate -s -1 "$E/$f"; else echo plain > "$E/$f"; echo "$f 6 $(sha256sum "$E/$f" | cut -d' ' -f1)" > "$E/list"; fi
  bad fetch "$H"; [ "$(files "$H/pitr")" = "$all" ] || fail "$x is stored"
done; ok

name=keeps_what_the_reference_keeps
cat > "$tmp/keep.py" <<'P'
import datetime as d, re, sys
names = sorted(l.strip() for l in sys.stdin)
today = d.datetime.now(d.timezone.utc).date()
bases = [(m[2], n, m[1], int(m[4], 16)) for n in names if (m := re.fullmatch(r"base-(\d+)-(\d{8}T\d{6}Z)-([0-9A-F]{8})([0-9A-F]{16})\.tar\.zst\.age", n))]
bases.sort()
day = lambda b: d.date(int(b[0][:4]), int(b[0][4:6]), int(b[0][6:8]))
monday = lambda x: x - d.timedelta(x.weekday())
month = lambda x: x.year * 12 + x.month
daily = bases[-7:]
keep, weeks, months = {b[1] for b in daily}, set(), set()
for b in bases:
    x = day(b)
    if (monday(today) - monday(x)).days < 28 and monday(x) not in weeks: keep.add(b[1])
    if month(today) - month(x) < 3 and month(x) not in months: keep.add(b[1])
    weeks.add(monday(x)); months.add(month(x))
for n in names:
    m = re.fullmatch(r"wal-(\d+)-([0-9A-F]{8})(?:([0-9A-F]{16})|\.history)\.zst\.age", n)
    if m and not m[3]: keep.add(n)
    if m and m[3]:
        need = [b[3] for b in daily if b[2] == m[1]]
        if need and int(m[3], 16) >= min(need): keep.add(n)
    if not m and not n.startswith("base-"): keep.add(n)
print("\n".join(sorted(keep)))
P
for step in 1 3; do   # a base every day, and a second machine that was often off
  reset
  for i in $(seq 1 $step 110); do echo old > "$H/pitr/$(b "$i" "$(seg $((1000 - 3 * i)))")"; done
  for n in $(seq 660 996); do echo old > "$H/pitr/$(w "$(seg "$n")")"; done
  echo old > "$H/pitr/wal-7-00000002.history.zst.age"; echo old > "$H/pitr/wal-6-$(seg 999).zst.age"; echo mine > "$H/pitr/notes.txt"; chmod 400 "$H/pitr/"*
  offer "$(b 0 "$(seg 997 00000002)")"; offer "$(w "$(seg 997 00000002)")"; all="$(files "$H/pitr")"; run fetch "$H" || true
  { echo "$all"; b 0 "$(seg 997 00000002)"; w "$(seg 997 00000002)"; } | python3 -I "$tmp/keep.py" > "$tmp/want"
  files "$H/pitr" | diff "$tmp/want" - > "$tmp/out" || fail "with a base every $step days: < too few, > too many"
done; ok
echo "all restore tests passed"
