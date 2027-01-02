#!/usr/bin/env bash
# Measures the hourly backups (OP-01) with a throwaway database: the size of a base, the size of the WAL of a day,
# idle and busy, and the time of a large restore. It also restores a second time to a later moment.
#   CI=true bash deploy/backup/tests/measure.sh        only on a throwaway machine, such as one of GitHub
# It needs Docker and about 15 GB of free disk space. MEASURE_CHAPTERS (200000) is the size of the large database.
set -euo pipefail
[ "${CI:-}" = true ] || { echo "this makes and destroys databases: only on a throwaway machine, with CI=true" >&2; exit 1; }
PG=vocuc-postgres-1
if docker inspect "$PG" > /dev/null 2>&1; then echo "a container $PG exists: this is not a throwaway machine" >&2; exit 1; fi
cd "$(dirname "$0")/../../.."
repo="$PWD"; tmp="$(mktemp -d)"; real_home="$HOME"; chapters="${MEASURE_CHAPTERS:-200000}"
export HOME="$tmp/server"; F="$HOME/vocuc/backup/pitr"; V="$HOME/vocuc/bin/vocuc-backup"
# A project name of its own cannot be used: the programs know the container by its name.
compose() { HOME="$real_home" docker compose -p vocuc --project-directory "$repo/deploy" -f "$repo/deploy/compose.yml" --env-file "$tmp/env" "$@" > "$tmp/compose.log" 2>&1; }
fail() { echo "FAIL $*" >&2; exit 1; }

case "$(uname -m)" in
  x86_64)  arch=amd64; hash=63d2f666efd5456eff86c956449ecb322f2b6eb6c5a5af4714ebb318650867cd ;;
  aarch64) arch=arm64; hash=2d6f8a8c3eb30f365103993601a71fce71e57eeccf6a4c43c42192f899eab436 ;;
  *) fail "no age for this machine" ;;
esac
curl -fsSL --retry 5 -o "$tmp/age.tgz" "https://github.com/FiloSottile/age/releases/download/v1.4.0/age-v1.4.0-linux-$arch.tar.gz"
echo "$hash  $tmp/age.tgz" | sha256sum -c --quiet -
tar xzf "$tmp/age.tgz" -C "$tmp"
"$tmp/age/age-keygen" -o "$tmp/private" 2> /dev/null
mkdir -p "$tmp/bin" "$HOME/vocuc/bin" "$HOME/vocuc/backup"
printf '#!/usr/bin/env bash\nexit 0\n' > "$tmp/bin/systemctl"
printf '#!/usr/bin/env bash\nHOME="%s" exec docker "$@"\n' "$real_home" > "$tmp/bin/vdocker"
chmod 755 "$tmp/bin/"*
export PATH="$tmp/bin:$PATH" VOCUC_VDOCKER="$tmp/bin/vdocker"
bash "$repo/deploy/backup/install.sh" > /dev/null
install -m 700 "$tmp/age/age" "$HOME/vocuc/bin/age"; sed -n 's/^# public key: //p' "$tmp/private" > "$HOME/vocuc/backup/recipient"
{ for v in VOCUC_PG_SUPERUSER_PASSWORD VOCUC_MIGRATOR_PASSWORD VOCUC_APP_PASSWORD VOCUC_READONLY_PASSWORD VOCUC_REVALIDATE_SECRET; do echo "$v=$(openssl rand -hex 16)"; done
  printf 'VOCUC_API_IMAGE=x\nVOCUC_WEB_IMAGE=x\nVOCUC_PUBLIC_ORIGIN=https://site.example\n'; } > "$tmp/env"

sql() { docker exec -i "$PG" psql -v ON_ERROR_STOP=1 -U postgres -d vocuc -qAtc "$1"; }
seal() {  # closes the segment, and waits until PostgreSQL has archived it
  local segment
  segment="$(sql 'select pg_walfile_name(pg_switch_wal())')"
  for _ in $(seq 600); do
    [ "$(sql "select coalesce(right(last_archived_wal, 16) >= right('$segment', 16), false) from pg_stat_archiver")" = t ] && return 0
    sleep 0.2
  done
  fail "$segment is never archived"
}
bytes() { find "$F" -name "$1" -printf '%s\n' | awk '{sum += $1} END {printf "%d", sum}'; }
mb() { awk -v b="$1" 'BEGIN {printf "%.1f MB", b / 1000000}'; }
database_size() { mb "$(sql "select pg_database_size('vocuc')")"; }

compose up -d postgres || { cat "$tmp/compose.log" >&2; fail "docker compose up"; }
for _ in $(seq 120); do docker exec "$PG" pg_isready -q -h 127.0.0.1 -U postgres -d vocuc 2> /dev/null && break; sleep 0.5; done
sql "create schema catalog; create table catalog.chapters (id bigint generated always as identity primary key, content text not null, views int not null default 0)"
# Random words: text that compresses about as well as a story does, not as well as a repeated line.
sql "create function catalog.story(words int) returns text language sql volatile as \$\$
  select string_agg((array['anh','đường','kiếm','trời','người','núi','sông','không','một','vô','cực','linh','khí','đan','sư','phụ','đêm','trăng','gió','lửa'])[1 + (random() * 19)::int]
    || chr(97 + (random() * 25)::int), ' ') from generate_series(1, words) \$\$"
"$V" wal; "$V" base
echo "== base of an empty site: $(mb "$(bytes 'base-*')"), database $(database_size)"

# Idle: PostgreSQL closes a segment every 10 minutes, but only if something has changed.
seal; "$V" wal; before="$(bytes 'wal-*')"
for _ in $(seq 6); do sql "insert into catalog.chapters (content) values ('x')"; seal; done
"$V" wal; hour=$(($(bytes 'wal-*') - before))
echo "== WAL of an idle database: $(mb "$hour") an hour (6 segments), $(mb $((hour * 24))) a day"

# Busy: 10 changes a second for an hour, one in ten of them a new chapter of about 1,000 words.
before="$(bytes 'wal-*')"
sql "do \$\$ begin for n in 1..36000 loop
  if n % 10 = 0 then insert into catalog.chapters (content) values (catalog.story(1000));
  else update catalog.chapters set views = views + 1 where id = 1 + n % 6; end if; commit; end loop; end \$\$"
seal; "$V" wal; hour=$(($(bytes 'wal-*') - before))
echo "== WAL of a busy database: $(mb "$hour") an hour (36,000 changes, 3,600 of them new chapters), $(mb $((hour * 24))) a day"

# Large
sql "insert into catalog.chapters (content) select catalog.story(1000 + (n % 2)) from generate_series(1, $chapters) n"
seal; "$V" wal
start=$SECONDS; "$V" base
newest="$(find "$F" -name 'base-*' -printf '%f\n' | sort | tail -n 1)"
echo "== base of a large site: $(mb "$(bytes "$newest")") in $((SECONDS - start)) s, database $(database_size), $chapters chapters"
sql "update catalog.chapters set views = views + 1"; seal
first="$(date -u +%Y-%m-%dT%H:%M:%SZ)"; sleep 2; sql "insert into catalog.chapters (content) values ('between')"; sleep 2
second="$(date -u +%Y-%m-%dT%H:%M:%SZ)"; sleep 2; sql "delete from catalog.chapters where id % 2 = 0"; seal; "$V" wal
restore() { VOCUC_RESTORE_KEY="$tmp/private" bash "$repo/deploy/backup/restore.sh" "$F" "$@"; }
start=$SECONDS; restore --until "$first"
echo "== large restore: $((SECONDS - start)) s, $(find "$F" -name 'wal-*' | wc -l) WAL files in the folder, $(mb "$(bytes 'wal-*')")"
[ "$(sql "select count(*) from catalog.chapters where content = 'between'")" = 0 ] || fail "restored too much"

# That was too early. The second restore finds the WAL of the first one in the folder, on a newer timeline.
sql "insert into catalog.chapters (content) values ('after the first restore')"; seal; "$V" wal
restore --until "$second"
[ "$(sql "select string_agg(content, ',') from catalog.chapters where content in ('between', 'after the first restore')")" = between ] \
  || fail "the second restore went to another state"
# Without a time it goes to the newest state: that after the second restore, not after the first.
sql "insert into catalog.chapters (content) values ('after the second restore')"; seal; "$V" wal
restore
[ "$(sql "select string_agg(content, ',' order by id) from catalog.chapters where content like '%restore' or content = 'between'")" = "between,after the second restore" ] \
  || fail "the third restore went to another state"
echo "== a second and a third restore go to the right state"
compose down -v || fail "the throwaway database is still there"
