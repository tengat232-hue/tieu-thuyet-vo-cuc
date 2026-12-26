#!/usr/bin/env bash
# Restores the database from base backups and WAL (OP-01), on a new server with an empty site. How to use it:
# deploy/backup/README.md, "Restore to a minute".
#   VOCUC_RESTORE_KEY=<file with the private key> deploy/backup/restore.sh <folder> [--until <YYYY-MM-DDTHH:MM:SSZ>]
#
# The folder is a copy of `pitr` on the second machine. The new database is made and started beside the running one,
# in the same volume. Only when it is complete, it takes the place of the running one, by renaming; until then
# every error ends with exit 1 and changes nothing. The replaced database is kept, never deleted.
set -euo pipefail
umask 077
export LC_ALL=C   # [0-9] means these ten signs and nothing else, and files sort by their bytes

say() { printf 'restore: %s\n' "$*" >&2; }
die() { say "$*"; [ "$REPLACED" = yes ] || say "nothing was replaced"; exit 1; }
usage() { echo "usage: VOCUC_RESTORE_KEY=<file> restore.sh <folder> [--until <YYYY-MM-DDTHH:MM:SSZ>]" >&2; exit 2; }
REPLACED=no
[ "$(id -u)" -ne 0 ] || die "do not run as root; run it as the deploy user"

VDOCKER="${VOCUC_VDOCKER:-$HOME/vocuc/bin/vdocker}"
AGE="$HOME/vocuc/bin/age"
BACKUP="$HOME/vocuc/backup"
PG=vocuc-postgres-1
TOOL=vocuc-restore                    # a second container with the same volume, without a network
WORK=/var/lib/postgresql/restore      # in the volume: the new database, until it is complete
ARCHIVE=/var/lib/postgresql/archive
SEGMENT_BYTES=16777216
RECOVERY_LIMIT=$((4 * 3600))
BASE='^base-([1-9][0-9]{0,19})-([0-9]{8}T[0-9]{6}Z)-([0-9A-F]{8})([0-9A-F]{8})000000([0-9A-F]{2})\.tar\.zst\.age$'
WAL='^wal-([1-9][0-9]{0,19})-([0-9A-F]{8})([0-9A-F]{8})000000([0-9A-F]{2})\.zst\.age$'
HISTORY='^wal-([1-9][0-9]{0,19})-([0-9A-F]{8})\.history\.zst\.age$'

# ---- arguments -----------------------------------------------------------------------------------
UNTIL=""; UNTIL_STAMP=""
case "$#:${2-}" in
  1:) ;;
  3:--until) UNTIL="$3" ;;
  *) usage ;;
esac
FOLDER="${1%/}"
{ [ -n "$FOLDER" ] && [ -d "$FOLDER" ] && [ -r "$FOLDER" ]; } || die "$1 is not a folder that can be read"
if [ "$#" = 3 ]; then
  if ! [[ "$UNTIL" =~ ^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}Z$ ]] \
    || [ "$(date -u -d "$UNTIL" +%Y-%m-%dT%H:%M:%SZ 2> /dev/null)" != "$UNTIL" ]; then
    die "--until '$UNTIL' is not a time like 2026-01-31T18:00:00Z (UTC)"
  fi
  UNTIL_STAMP="${UNTIL//[-:]/}"
fi
KEY="${VOCUC_RESTORE_KEY:-}"
[ -n "$KEY" ] || die "VOCUC_RESTORE_KEY must name the file with the private key"
{ [ -f "$KEY" ] && [ -r "$KEY" ]; } || die "the file with the private key, $KEY, does not exist or cannot be read"
{ [ -f "$AGE" ] && [ -x "$AGE" ]; } || die "$AGE is not installed (deploy/backup/README.md)"

# ---- the running database ------------------------------------------------------------------------
main_sql() { "$VDOCKER" exec "$PG" psql -v ON_ERROR_STOP=1 -U postgres -d postgres -qAtc "$1" < /dev/null; }
wait_for_main() {
  local try
  for try in {1..120}; do
    if "$VDOCKER" exec "$PG" pg_isready -q -h 127.0.0.1 -U postgres < /dev/null 2> /dev/null; then return 0; fi
    [ "$try" = 120 ] || sleep 1
  done
  return 1
}
IMAGE="$("$VDOCKER" inspect -f '{{.Image}}' "$PG")" || die "there is no container $PG: install the site first (deploy/README.md)"
for name in vocuc-api-1 vocuc-worker-1; do
  running="$("$VDOCKER" inspect -f '{{.State.Running}}' "$name" 2> /dev/null)" || running=no
  [ "$running" != true ] || die "$name is running and would write into the database that is replaced: stop the site first (deploy/backup/README.md)"
done
wait_for_main || die "the database in $PG does not answer"
{ DATA="$(main_sql 'show data_directory')" && CONFIG="$(main_sql 'show config_file')"; } || die "the database does not say where its files are"
[[ "$DATA" =~ ^/var/lib/postgresql/[A-Za-z0-9_/.-]+$ && "$DATA" != "$WORK"* && "$CONFIG" == /* ]] || die "the database has its files in $DATA, not in the volume"

# No backup may be made meanwhile: it would mix two databases. This waits for one that is being made.
mkdir -p "$BACKUP" || die "$BACKUP cannot be written"
exec 7> "$BACKUP/.lock" 8> "$BACKUP/.lock-base" 9> "$BACKUP/.lock-wal"
{ flock -w 300 7 && flock -w 300 8 && flock -w 60 9; } || die "a backup is being made; try again later"

# ---- the second container ------------------------------------------------------------------------
JOB=""; TARGET_SETTINGS=()
tool() { "$VDOCKER" exec -i "$TOOL" "$@"; }
remove_tool() { if "$VDOCKER" inspect "$TOOL" > /dev/null 2>&1; then "$VDOCKER" rm -f "$TOOL" > /dev/null; fi; }
clean_up() {
  local code=$?
  trap '' INT TERM HUP
  { remove_tool && "$VDOCKER" run --rm --network none --user 999:999 --volumes-from "$PG" --entrypoint rm "$IMAGE" -rf -- "${WORK:?}"; } \
    || say "$WORK in the volume of the database cannot be deleted; the next restore does it"
  if [ -n "$JOB" ]; then wait "$JOB" 2> /dev/null || JOB=""; fi
  exit "$code"
}
remove_tool || die "the container $TOOL of an earlier restore cannot be removed"
trap clean_up EXIT
trap 'say "stopped by a signal"; exit 130' INT
trap 'say "stopped by a signal"; exit 143' TERM HUP
"$VDOCKER" run -d --name "$TOOL" --init --network none --user 999:999 --cap-drop ALL --security-opt no-new-privileges \
  --shm-size 128m --volumes-from "$PG" --entrypoint sleep "$IMAGE" infinity > /dev/null || die "the container for the restore does not start"
{ tool rm -rf -- "${WORK:?}" && tool mkdir -m 700 "$WORK" "$WORK/wal" "$WORK/look"; } || die "the volume of the database cannot be written"

open_file() {  # the readable content; the key stays outside the container
  "$AGE" -d -i "$KEY" < "$FOLDER/$1" || { say "$1 cannot be opened with the key in $KEY: it was made for another key, or the file is damaged"; return 1; }
}

# ---- what is in the folder -----------------------------------------------------------------------
segment() { printf '%08X%08X000000%02X' "$1" $(($2 / 256)) $(($2 % 256)); }   # segment TIMELINE NUMBER
lsn() { [[ "$1" =~ ^([0-9A-F]{1,8})/([0-9A-F]{1,8})$ ]] && echo $((16#${BASH_REMATCH[1]} * 4294967296 + 16#${BASH_REMATCH[2]})); }

# The database is the one of the newest base (before the wanted time). Its files are the only ones that count.
SYSTEM=""; newest=""
for file in "$FOLDER"/base-*; do
  if [ -f "$file" ] && [[ "${file##*/}" =~ $BASE ]]; then
    stamp="${BASH_REMATCH[2]}"
    if [[ -z "$UNTIL_STAMP" || ! "$stamp" > "$UNTIL_STAMP" ]] && [[ ! "$stamp" < "$newest" ]]; then SYSTEM="${BASH_REMATCH[1]}"; newest="$stamp"; fi
  fi
done
[ -n "$SYSTEM" ] || die "there is no base backup${UNTIL:+ from before $UNTIL} in $FOLDER"

declare -A HISTORIES=() SEGMENTS=() LAST=()   # by timeline; by "<timeline> <number>"; the last number of a timeline
BASES=(); lines=(); HIGHEST=1; HIGHEST_USED=0; LOWEST=0
for file in "$FOLDER/base-$SYSTEM-"* "$FOLDER/wal-$SYSTEM-"*; do
  name="${file##*/}"
  [ -f "$file" ] || continue
  if [[ "$name" =~ $HISTORY ]]; then
    timeline=$((16#${BASH_REMATCH[2]})); HISTORIES[$timeline]="$name"
  else
    if [[ "$name" =~ $BASE ]]; then
      timeline=$((16#${BASH_REMATCH[3]})); number=$((16#${BASH_REMATCH[4]} * 256 + 16#${BASH_REMATCH[5]}))
      lines+=("${BASH_REMATCH[2]} $timeline $number $name")
    elif [[ "$name" =~ $WAL ]]; then
      timeline=$((16#${BASH_REMATCH[2]})); number=$((16#${BASH_REMATCH[3]} * 256 + 16#${BASH_REMATCH[4]}))
      SEGMENTS["$timeline $number"]="$name"
      if [ "$number" -gt "${LAST[$timeline]:--1}" ]; then LAST[$timeline]=$number; fi
    else
      continue
    fi
    if [ "$timeline" -gt "$HIGHEST_USED" ]; then HIGHEST_USED=$timeline; fi
    if [ "$LOWEST" = 0 ] || [ "$timeline" -lt "$LOWEST" ]; then LOWEST=$timeline; fi
  fi
  if [ "$timeline" -gt "$HIGHEST" ]; then HIGHEST=$timeline; fi
done
{ [ "$LOWEST" -ge 1 ] && [ "$HIGHEST" -le 1000 ]; } || die "a timeline number in $FOLDER is wrong"
sorted="$(printf '%s\n' "${lines[@]}" | sort -r)" || die "the base backups cannot be sorted"
mapfile -t BASES <<< "$sorted"   # "<time> <timeline> <number> <name>", newest first

# Every restore begins a new timeline, and its history names the older ones and where each of them ended. All
# histories go to PostgreSQL, so that the new timeline gets a number that was never used.
declare -A PARENTS=()   # timeline -> "<parent> <end of the parent> …", oldest first
for ((timeline = 2; timeline <= HIGHEST; timeline++)); do
  target="$WORK/wal/$(printf '%08X' "$timeline").history.zst"; name="${HISTORIES[$timeline]:-}"; parents=""
  if [ -z "$name" ]; then
    # shellcheck disable=SC2016  # runs in the container
    tool bash -c 'zstd -qc < /dev/null > "$0"' "$target" < /dev/null || die "the volume of the database cannot be written"
    continue
  fi
  # shellcheck disable=SC2016  # runs in the container
  text="$(open_file "$name" | tool bash -c 'set -e; cat > "$0"; zstd -dqc -- "$0"' "$target")" || die "$name cannot be used"
  while IFS= read -r line; do
    if [[ "$line" =~ ^[[:space:]]*(#.*)?$ ]]; then continue; fi
    [[ "$line" =~ ^[[:space:]]*([1-9][0-9]{0,8})[[:space:]]+([0-9A-F]{1,8}/[0-9A-F]{1,8})([[:space:]].*)?$ ]] || die "$name is not the history of a timeline"
    parents+="${BASH_REMATCH[1]} $(lsn "${BASH_REMATCH[2]}") "
  done <<< "$text"
  [ -n "$parents" ] || die "$name is not the history of a timeline"
  PARENTS[$timeline]="$parents"
done

# ---- which timeline ------------------------------------------------------------------------------
began() {  # began TIMELINE -> BEGAN: the time of its first change, so of the restore that began it
  local parents=() switch number segment name said
  BEGAN=""
  read -r -a parents <<< "${PARENTS[$1]}"
  switch="${parents[-1]}"
  for number in $((switch / SEGMENT_BYTES)) $((switch / SEGMENT_BYTES + 1)); do
    name="${SEGMENTS["$1 $number"]:-}"; segment="$(segment "$1" "$number")"
    [ -n "$name" ] || return 0
    # shellcheck disable=SC2016  # runs in the container
    open_file "$name" | tool bash -c 'zstd -dqc > "$0"' "$WORK/look/$segment" || die "$name cannot be used"
    [ "$switch" -ge $((number * SEGMENT_BYTES)) ] || switch=$((number * SEGMENT_BYTES))
    # pg_waldump ends with an error where the file has no more records; what counts is what it found before.
    # shellcheck disable=SC2016  # runs in the container
    said="$(tool bash -c 'TZ=UTC pg_waldump "$@" 2> /dev/null; exit 0' - -p "$WORK/look" -t "$1" -r Transaction \
      -s "$(printf '%X/%X' $((switch / 4294967296)) $((switch % 4294967296)))" "$segment" < /dev/null)" || die "$name cannot be used"
    if [[ "$said" =~ COMMIT\ ([0-9]{4})-([0-9]{2})-([0-9]{2})\ ([0-9]{2}):([0-9]{2}):([0-9]{2}) ]]; then
      BEGAN="${BASH_REMATCH[1]}${BASH_REMATCH[2]}${BASH_REMATCH[3]}T${BASH_REMATCH[4]}${BASH_REMATCH[5]}${BASH_REMATCH[6]}Z"
      return 0
    fi
  done
}
TARGET=0       # the timeline to restore
STOP=""        # an address in the WAL: go to there and not further
ALONE=""       # a base that is restored without any WAL
if [ -z "$UNTIL" ]; then
  TARGET=$HIGHEST_USED
  if [ "$HIGHEST" -gt "$HIGHEST_USED" ] && [ -n "${PARENTS[$HIGHEST]:-}" ]; then
    # The last restore was made, but nothing that happened after it was collected: go to where it stopped.
    read -r -a parents <<< "${PARENTS[$HIGHEST]}"
    TARGET="${parents[-2]}"; STOP="${parents[-1]}"
  fi
else
  for line in "${BASES[@]}"; do
    read -r stamp timeline number name <<< "$line"
    if [ "$stamp" = "$UNTIL_STAMP" ]; then ALONE="$name"; TARGET=$timeline; fi
  done
  # The timeline that was in use at that moment: the newest one that had begun.
  for ((candidate = HIGHEST_USED; TARGET == 0; candidate--)); do
    if [ "$candidate" -le "$LOWEST" ]; then TARGET=$LOWEST; break; fi
    for line in "${BASES[@]}"; do
      read -r stamp timeline number name <<< "$line"
      if [ "$timeline" = "$candidate" ] && [[ ! "$stamp" > "$UNTIL_STAMP" ]]; then TARGET=$candidate; fi
    done
    if [ "$TARGET" = 0 ] && [ -n "${LAST[$candidate]:-}" ] && [ -n "${PARENTS[$candidate]:-}" ]; then
      began "$candidate"
      [ -n "$BEGAN" ] || die "it cannot be found out when timeline $candidate began, so which database was in use at $UNTIL. If it is an older one, move the files wal-$SYSTEM-$(printf '%08X' "$candidate")* out of the folder and try again"
      if [[ ! "$BEGAN" > "$UNTIL_STAMP" ]]; then TARGET=$candidate; fi
    fi
  done
fi
read -r -a CHAIN <<< "${PARENTS[$TARGET]:-} $TARGET ${STOP:-9223372036854775807}"   # "<timeline> <its end>", oldest first

# ---- which base, which WAL -----------------------------------------------------------------------
check_segment() {  # check_segment NAME TIMELINE NUMBER: it is whole, and it is what its name says
  local said word=()
  # shellcheck disable=SC2016  # runs in the container
  said="$(open_file "$1" | tool bash -c 'set -euo pipefail; cat > "$0"; zstd -dqc -- "$0" | { head -c 40 | od -An -v -tu4; wc -c; }' "$WORK/wal/$(segment "$2" "$3").zst")" \
    || die "$1 cannot be used"
  read -r -d '' -a word <<< "$said" || [ "${#word[@]}" = 11 ] || die "$1 is not a WAL segment"
  # The first page: flags (2: it is the first of a file), timeline, address, system identifier, sizes.
  if [ $((word[10] + 40)) != "$SEGMENT_BYTES" ] || [ $((word[0] >> 16 & 2)) = 0 ] || [ "${word[8]}" != "$SEGMENT_BYTES" ]; then
    die "$1 is not a whole WAL segment"
  fi
  [ "$(printf '%u' $((word[7] << 32 | word[6])))" = "$SYSTEM" ] || die "$1 holds WAL of another database than its name says"
  [ $((word[3] << 32 | word[2])) = $(($3 * SEGMENT_BYTES)) ] || die "$1 holds another segment than its name says"
  # An older timeline is right in the first segment after a restore: it begins as a copy.
  [ "${word[1]}" -le "$2" ] || die "$1 holds WAL of a later timeline than its name says"
}
unpack_base() {  # unpack_base NAME -> BASE_END: from this address on the base is consistent
  local said
  { tool rm -rf -- "${WORK:?}/data" && tool mkdir -m 700 "$WORK/data"; } || die "the volume of the database cannot be written"
  # shellcheck disable=SC2016  # runs in the container
  open_file "$1" | tool bash -c 'set -o pipefail; zstd -dqc | tar x -C "$0"' "$WORK/data" || die "$1 cannot be unpacked"
  said="$(tool pg_verifybackup -q -n "$WORK/data" 2>&1 < /dev/null)" || die "$1 is not a whole base backup: ${said:0:500}"
  said="$(tool pg_controldata -D "$WORK/data" < /dev/null)" || die "$1 holds no database"
  [[ "$said" =~ Database\ system\ identifier:\ +([0-9]+) && "${BASH_REMATCH[1]}" = "$SYSTEM" ]] || die "$1 holds another database than its name says"
  said="$(tool grep -o '"End-LSN": "[0-9A-F/]*"' "$WORK/data/backup_manifest" < /dev/null | tail -n 1)" || die "$1 does not say where it ends"
  said="${said#*: \"}"
  BASE_END="$(lsn "${said%\"}")" || die "$1 does not say where it ends"
}
list_needed() {  # list_needed NUMBER -> NEEDED: "<timeline> <number> <name>" from there on; GAP: the first missing segment
  local number last i timeline
  NEEDED=(); GAP=""
  last="${LAST[$TARGET]:--1}"
  if [ -n "$STOP" ]; then last=$(((STOP - 1) / SEGMENT_BYTES)); fi
  for ((number = $1; number <= last; number++)); do
    # A segment in which a timeline ended is in the next one too, from its beginning.
    for ((i = 0; number >= CHAIN[i + 1] / SEGMENT_BYTES && i + 2 < ${#CHAIN[@]}; i += 2)); do :; done
    timeline="${CHAIN[i]}"
    if [ -z "${SEGMENTS["$timeline $number"]:-}" ]; then GAP="$(segment "$timeline" "$number")"; return 0; fi
    NEEDED+=("$timeline $number ${SEGMENTS["$timeline $number"]}")
  done
}

CHOSEN=""; NEEDED=(); GAP=""
for line in "${BASES[@]}"; do
  read -r stamp timeline number name <<< "$line"
  if [ -n "$ALONE" ] && [ "$name" != "$ALONE" ]; then continue; fi
  if [ -n "$UNTIL" ] && [[ "$stamp" > "$UNTIL_STAMP" ]]; then continue; fi
  limit=""
  for ((i = 0; i < ${#CHAIN[@]}; i += 2)); do if [ "${CHAIN[i]}" = "$timeline" ]; then limit="${CHAIN[i + 1]}"; fi; done
  # A base that was made after the moment to which its timeline was taken back later does not lead there.
  if [ -z "$limit" ] || [ $((number * SEGMENT_BYTES)) -gt "$limit" ]; then continue; fi
  if [ -z "$ALONE" ]; then
    list_needed "$number"
    if [ -z "$UNTIL" ] && [ -n "$GAP" ]; then
      die "WAL segment $GAP is missing in $FOLDER. Without it only the time before can be restored: use --until"
    fi
  fi
  say "checking $name"
  unpack_base "$name"
  if [ "$BASE_END" -gt "$limit" ]; then say "$name was made too late for this restore; trying the one before"; continue; fi
  CHOSEN="$name"; CHOSEN_STAMP="$stamp"
  break
done
[ -n "$CHOSEN" ] || die "there is no base backup${UNTIL:+ from before $UNTIL} in $FOLDER from which timeline $TARGET can be reached"
[ "${#NEEDED[@]}" = 0 ] || say "checking ${#NEEDED[@]} WAL segments"
for line in "${NEEDED[@]}"; do
  read -r timeline number name <<< "$line"
  check_segment "$name" "$timeline" "$number"
done

# ---- the new database, beside the running one ----------------------------------------------------
new_sql() { tool psql -v ON_ERROR_STOP=1 -h /tmp -U postgres -d postgres -qAtc "$1" < /dev/null; }
recover() {  # recover SETTING...: starts it, and waits until everything is replayed; 1 if it ends before
  local setting settings=() start=$SECONDS
  for setting in "$@"; do settings+=(-c "$setting"); done
  tool touch "$WORK/data/recovery.signal" < /dev/null || return 1
  # All of this is on the command line, so nothing of it stays. Its WAL waits for the archive_command of the real start.
  # shellcheck disable=SC2016  # runs in the container
  "$VDOCKER" exec "$TOOL" bash -c 'exec postgres -D "$0/data" "$@" > "$0/log" 2>&1' "$WORK" -c "config_file=$CONFIG" \
    -c listen_addresses= -c unix_socket_directories=/tmp -c shared_buffers=128MB -c archive_command= -c hot_standby=off \
    -c "restore_command=zstd -dqf -o \"%p\" $WORK/wal/%f.zst" -c "recovery_target_timeline=$TARGET" -c recovery_target_action=promote \
    "${settings[@]}" < /dev/null > /dev/null 2>&1 &
  JOB=$!
  until tool pg_isready -q -h /tmp -U postgres < /dev/null 2> /dev/null; do
    if ! kill -0 "$JOB" 2> /dev/null; then
      JOB=""; return 1
    fi
    [ $((SECONDS - start)) -lt "$RECOVERY_LIMIT" ] || { say "it takes too long"; return 1; }
    sleep 0.5
  done
}
if [ -n "$ALONE" ]; then
  TARGET_SETTINGS=(recovery_target=immediate)
elif [ -n "$UNTIL" ]; then
  TARGET_SETTINGS=("recovery_target_time=${UNTIL:0:10} ${UNTIL:11:8}+00")
elif [ -n "$STOP" ]; then
  TARGET_SETTINGS=("recovery_target_lsn=$(printf '%X/%X' $((STOP / 4294967296)) $((STOP % 4294967296)))" recovery_target_inclusive=off)
fi
not_replayed() {
  tool grep -E 'FATAL|PANIC|ERROR' "$WORK/log" < /dev/null | tail -n 5 >&2 || say "its log says nothing"
  die "PostgreSQL could not replay the WAL after $CHOSEN"
}
say "replaying the WAL${UNTIL:+ until $UNTIL}"
if ! recover "${TARGET_SETTINGS[@]}"; then
  if [ "${#TARGET_SETTINGS[@]}" = 0 ] || ! tool grep -q 'recovery ended before configured recovery target was reached' "$WORK/log" < /dev/null; then not_replayed; fi
  [ -z "$GAP" ] || die "$UNTIL cannot be reached: WAL segment $GAP is missing in $FOLDER. The base backup alone can be restored with --until ${CHOSEN_STAMP:0:4}-${CHOSEN_STAMP:4:2}-${CHOSEN_STAMP:6:2}T${CHOSEN_STAMP:9:2}:${CHOSEN_STAMP:11:2}:${CHOSEN_STAMP:13:2}Z"
  say "NOTE: the collected WAL has no change after ${UNTIL:-that point}, so all of it is restored. What was changed later, but not collected, is lost"
  recover || not_replayed
fi

[ "$(new_sql 'select pg_is_in_recovery()')" = f ] || die "the new database does not leave recovery"
last="$(new_sql "select to_char(pg_last_xact_replay_timestamp() at time zone 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"')")" || last=""

# The base brought the passwords of the old server back. The site here has those of this server: take them over, as
# the hashes that the running database holds. They are never shown, also not in an error message.
roles="$(new_sql "select string_agg(quote_literal(rolname), ',') from pg_authid")" || die "the roles cannot be read"
passwords="$(main_sql "select format('alter role %I password %L;', rolname, rolpassword) from pg_authid where rolpassword is not null and rolname in ($roles)")" \
  || die "the passwords of this server cannot be read"
[[ "$passwords" == *vocuc_app* ]] || die "the running database has no password for vocuc_app: this is not an installed site"
printf '%s\n' "$passwords" | tool psql -v ON_ERROR_STOP=1 -h /tmp -U postgres -d postgres -q > /dev/null 2>&1 || die "the passwords of this server cannot be set"

tool pg_ctl stop -s -w -t 600 -m fast -D "$WORK/data" < /dev/null || die "the new database does not stop"
code=0; wait "$JOB" || code=$?
JOB=""
[ "$code" = 0 ] || die "the new database ended with exit $code"
said="$(tool pg_controldata -D "$WORK/data" < /dev/null)" || die "the new database cannot be read"
[[ "$said" =~ Database\ cluster\ state:\ +shut\ down$'\n' ]] || die "the new database was not shut down cleanly"

# ---- it takes the place of the running one -------------------------------------------------------
KEPT="/var/lib/postgresql/replaced-$(date -u +%Y%m%dT%H%M%SZ)"
# Only renames inside one file system; if one fails, those before are taken back.
# shellcheck disable=SC2016  # runs in the container
EXCHANGE='set -euo pipefail; data="$0"; kept="$1"; new="$2"; archive="$3"
  mkdir "$kept"
  mv -T "$data" "$kept/data"
  if [ -e "$archive" ] && ! mv -T "$archive" "$kept/archive"; then mv -T "$kept/data" "$data"; exit 1; fi
  if ! mv -T "$new" "$data"; then
    mv -T "$kept/data" "$data"
    if [ -e "$kept/archive" ]; then mv -T "$kept/archive" "$archive"; fi
    exit 1
  fi
  sync "$kept" "$data" "${data%/*}" /var/lib/postgresql'
# shellcheck disable=SC2016  # runs in the container
TAKE_BACK='set -euo pipefail; data="$0"; kept="$1"; work="$2"; archive="$3"
  mv -T "$data" "$work/failed"
  mv -T "$kept/data" "$data"
  if [ -e "$archive" ]; then mv -T "$archive" "$work/failed-archive"; fi
  if [ -e "$kept/archive" ]; then mv -T "$kept/archive" "$archive"; fi
  sync "$data" "${data%/*}" /var/lib/postgresql'
is_restored() {
  "$VDOCKER" start "$PG" > /dev/null && wait_for_main \
    && [ "$(main_sql 'select system_identifier from pg_control_system()')" = "$SYSTEM" ] && [ "$(main_sql 'select pg_is_in_recovery()')" = f ]
}
trap '' INT TERM HUP   # from here on it goes to the end
say "everything is checked and replayed; replacing the database of $PG"
if ! "$VDOCKER" stop -t 120 "$PG" > /dev/null; then
  "$VDOCKER" start "$PG" > /dev/null || say "$PG does not start: start it by hand"
  die "$PG does not stop"
fi
if ! tool bash -c "$EXCHANGE" "$DATA" "$KEPT" "$WORK/data" "$ARCHIVE" < /dev/null; then
  "$VDOCKER" start "$PG" > /dev/null || say "$PG does not start: start it by hand"
  die "the files cannot be exchanged. If $KEPT/data exists in the volume, that is the database from before"
fi
REPLACED=yes
if ! is_restored; then
  say "the restored database does not run in $PG; taking the one from before back"
  "$VDOCKER" stop -t 120 "$PG" > /dev/null || die "$PG does not stop. The database from before is in the volume, in $KEPT/data"
  tool bash -c "$TAKE_BACK" "$DATA" "$KEPT" "$WORK" "$ARCHIVE" < /dev/null || die "that failed. The database from before is in the volume, in $KEPT/data"
  REPLACED=no
  { "$VDOCKER" start "$PG" > /dev/null && wait_for_main; } || say "$PG does not start: start it by hand"
  die "the restored database did not run"
fi

say "restored: $CHOSEN and ${#NEEDED[@]} WAL segments, timeline $TARGET"
say "the last change in it is from ${last:-before the end of the base backup}"
say "NOTE: accounts deleted after ${UNTIL:-${last:-${CHOSEN_STAMP}}} exist again. Delete them again: deploy/backup/README.md, \"Accounts that exist again\""
say "the replaced database is kept in the volume: $KEPT. When the site is checked, delete it: $VDOCKER exec $PG rm -r $KEPT"
say "now start the site: deploy/backup/README.md, \"Restore to a minute\""
