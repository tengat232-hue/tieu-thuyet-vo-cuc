#!/usr/bin/env bash
# Encrypted backups of the database, on the server (M0-36, OP-01). How to use it: deploy/backup/README.md.
#   vocuc-backup             makes one daily dump in ~/vocuc/backup/files, and keeps the 14 newest
#   vocuc-backup base        makes one base backup in ~/vocuc/backup/pitr
#   vocuc-backup wal         encrypts every waiting WAL file into ~/vocuc/backup/pitr, then deletes what is older than 3 days
#   vocuc-backup serve       answers the second machine; the only command that its ssh key may run
#   vocuc-backup status      the newest dump and the last collection; exit 1 if one of them is too old
#   vocuc-backup wal-status  the same for base and WAL, and how much is waiting
#
# This machine holds only the public key: it can make backups, but not read them. Dump and base go to age through
# pipes, so they are never on a disk unencrypted, whenever this script is killed.
set -euo pipefail
umask 077
export LC_ALL=C   # [0-9] means these ten signs and nothing else, and files sort by their bytes

usage() { echo "usage: vocuc-backup [base | wal | serve | status | wal-status]" >&2; exit 2; }
[ "$(id -u)" -ne 0 ] || { echo "vocuc-backup: do not run as root" >&2; exit 1; }

VDOCKER="${VOCUC_VDOCKER:-$HOME/vocuc/bin/vdocker}"
AGE="$HOME/vocuc/bin/age"
BACKUP="$HOME/vocuc/backup"
FILES="$BACKUP/files"
RECIPIENT="$BACKUP/recipient"    # the public key
FETCHED="$BACKUP/fetched"        # <UTC time> <name>: what the second machine has collected
LOG="$BACKUP/backup.log"
PARTIAL="$BACKUP/.partial"       # encrypted; not in files/, so nobody can take it for a backup

KEEP=14
STEP_LIMIT=3600                  # seconds for the dump; ends it inside the container too
BACKUP_MAX_AGE=$((26 * 3600))
FETCH_MAX_AGE=$((48 * 3600))
NAME='^vocuc-[0-9]{8}T[0-9]{6}Z\.dump\.age$'

# Base backups and WAL (OP-01). `base`, `wal` and the dump have a lock each: `wal` must not wait for the others.
PG=vocuc-postgres-1
PITR="$BACKUP/pitr"
SUMS="$BACKUP/pitr-sums"         # <name>: SHA-256 of the readable file ("-" for a base) and of the encrypted one
                                 # <name>.fetched: the second machine has collected it
ASKED="$BACKUP/pitr-asked"       # <UTC time>: when the second machine last got the whole list
ARCHIVE=/var/lib/postgresql/archive   # in the container: where archive_command puts the readable files
SEGMENT_BYTES=16777216
SERVER_KEEPS_MINUTES=$((3 * 24 * 60))
ASKED_MAX_AGE=$((30 * 60))
WAITING_MAX=1000000000
BASE_NAME='^base-([1-9][0-9]{0,19})-([0-9]{8}T[0-9]{6}Z)-([0-9A-F]{24})\.tar\.zst\.age$'
WAL_NAME='^wal-([1-9][0-9]{0,19})-([0-9A-F]{24}|[0-9A-F]{8}\.history)\.zst\.age$'

now() { date -u +%Y-%m-%dT%H:%M:%SZ; }
log() {
  local line
  line="$(now) $*"
  printf '%s\n' "$line" >&2
  printf '%s\n' "$line" >> "$LOG" || echo "backup.log cannot be written" >&2
}
refuse() { log "no backup was made: $*"; exit 1; }

is_backup() { [[ "$1" =~ $NAME && -f "$FILES/$1" && ! -L "$FILES/$1" ]]; }
find_backups() {  # -> BACKUPS, oldest first; everything with another name belongs to somebody else
  local file
  BACKUPS=()
  for file in "$FILES"/vocuc-*.dump.age; do
    if is_backup "${file##*/}"; then BACKUPS+=("${file##*/}"); fi
  done
}

# ---- vocuc-backup --------------------------------------------------------------------------------
in_postgres() { "$VDOCKER" exec "$@" 2> /dev/null; }
wait_for_database() {  # after a restart of the machine a missed run starts before the database is ready
  local try
  for try in {1..12}; do
    if in_postgres vocuc-postgres-1 pg_isready -q -h 127.0.0.1 -U postgres -d vocuc < /dev/null; then return 0; fi
    [ "$try" = 12 ] || sleep 5
  done
  return 1
}
part() {  # part NAME COMMAND...: one part of the pipeline; says which one failed
  local name="$1" code=0
  shift
  "$@" || code=$?
  [ "$code" = 0 ] || log "$name failed (exit $code)"
  return "$code"
}
dump_encrypted() {  # one stream to two readers: age, and pg_restore, which reads all of it
  {
    part "pg_dump" in_postgres vocuc-postgres-1 timeout "$STEP_LIMIT" pg_dump -U postgres -d vocuc -Fc < /dev/null \
      | part "passing on the dump" tee /dev/fd/3 \
      | part "reading the dump back" in_postgres -i vocuc-postgres-1 timeout "$STEP_LIMIT" pg_restore -f /dev/null > /dev/null
  } 3>&1 | part "age" "$AGE" -R "$RECIPIENT" > "$PARTIAL"
}
delete_old() {
  find_backups
  [ "${#BACKUPS[@]}" -gt "$KEEP" ] || return 0
  (cd "$FILES" && rm -f -- "${BACKUPS[@]:0:${#BACKUPS[@]}-KEEP}")
}

backup() {
  local name key
  { mkdir -p "$FILES" && chmod 700 "$BACKUP" "$FILES"; } || { echo "vocuc-backup: $FILES cannot be written" >&2; exit 1; }
  # Every program of this run holds the lock too: a new run cannot start while a part of a killed one still works.
  exec 9> "$BACKUP/.lock"
  flock -n 9 || refuse "another run is working"
  trap 'rm -f -- "$PARTIAL"' EXIT
  trap 'log "stopped by a signal"; exit 130' INT
  trap 'log "stopped by a signal"; exit 143' TERM HUP
  rm -f -- "$PARTIAL"   # of a killed run

  { [ -f "$AGE" ] && [ -x "$AGE" ]; } || refuse "$AGE is not installed (deploy/backup/README.md)"
  { [ -f "$RECIPIENT" ] && key="$(cat "$RECIPIENT")"; } || refuse "$RECIPIENT, the file with the public key, is missing"
  [[ "$key" =~ ^age1[a-z0-9]+$ ]] || refuse "$RECIPIENT must hold one public key, one line that starts with age1"
  "$AGE" -R "$RECIPIENT" < /dev/null > /dev/null 2>&1 || refuse "age does not accept the key in $RECIPIENT"
  wait_for_database || refuse "the database does not answer"

  name="vocuc-$(date -u +%Y%m%dT%H%M%SZ).dump.age"
  dump_encrypted || refuse "the dump failed, was cut off, or was not encrypted"
  [ "$(head -c 21 "$PARTIAL")" = age-encryption.org/v1 ] || refuse "the result is not an encrypted file"
  { sync "$PARTIAL" && [ ! -e "$FILES/$name" ] && mv -nT "$PARTIAL" "$FILES/$name" && [ ! -e "$PARTIAL" ] && sync "$FILES"; } \
    || refuse "$FILES/$name cannot be written"
  log "backup $name, $(stat -c %s "$FILES/$name") bytes"
  delete_old || { log "old backups cannot be deleted"; exit 1; }
}

# ---- vocuc-backup base, vocuc-backup wal ---------------------------------------------------------
is_pitr() { [[ "$1" =~ $BASE_NAME || "$1" =~ $WAL_NAME ]] && [ -f "$PITR/$1" ] && [ ! -L "$PITR/$1" ]; }
stop() { log "$COMMAND: $*"; exit 1; }
find_newest_base() {  # -> NEWEST and STAMP, the time in its name; both empty if there is none
  local file name
  NEWEST=""; STAMP=""
  for file in "$PITR"/base-*; do
    name="${file##*/}"
    if is_pitr "$name" && [[ "$name" =~ $BASE_NAME && ! "${BASH_REMATCH[2]}" < "$STAMP" ]]; then
      NEWEST="$name"; STAMP="${BASH_REMATCH[2]}"
    fi
  done
}

start_pitr() {  # start_pitr COMMAND: folders, lock, traps, key
  local key
  COMMAND="$1"
  { mkdir -p "$PITR" "$SUMS" && chmod 700 "$BACKUP" "$PITR" "$SUMS"; } || { echo "vocuc-backup: $PITR cannot be written" >&2; exit 1; }
  exec 9> "$BACKUP/.lock-$COMMAND"
  flock -n 9 || stop "another run is working"
  PARTIAL="$BACKUP/.partial-$COMMAND"
  trap 'rm -f -- "${PARTIAL:?}"' EXIT
  trap 'log "$COMMAND: stopped by a signal"; exit 130' INT
  trap 'log "$COMMAND: stopped by a signal"; exit 143' TERM HUP
  rm -f -- "${PARTIAL:?}"   # of a killed run

  { [ -f "$AGE" ] && [ -x "$AGE" ]; } || stop "$AGE is not installed (deploy/backup/README.md)"
  { [ -f "$RECIPIENT" ] && key="$(cat "$RECIPIENT")"; } || stop "$RECIPIENT, the file with the public key, is missing"
  [[ "$key" =~ ^age1[a-z0-9]+$ ]] || stop "$RECIPIENT must hold one public key, one line that starts with age1"
}

# This machine cannot open what it has encrypted. So a file counts only after three proofs: the compressed stream is
# read back and gives the same content, age got what was read back, and its file is as long as so many bytes need
# (a header, 16 bytes, and 16 more for each piece of 64 KiB).
# shellcheck disable=SC2016  # runs in the container
READ_BACK='set -euo pipefail; { { tee /dev/fd/3 | wc -c | sed "s/^ */bytes /" >&4; } 3>&1 | zstd -dqc | '
encrypt() {  # encrypt WHAT READER COMMAND...: the output of COMMAND in the container goes to PARTIAL; READ is what READER said
  local what="$1" reader="$2" count pieces
  shift 2
  READ="$(
    {
      {
        part "$what" "$VDOCKER" exec "$PG" "$@" < /dev/null \
          | part "passing on $what" tee /dev/fd/3 \
          | part "reading back $what" "$VDOCKER" exec -i "$PG" bash -c "$READ_BACK$reader; } 4>&1" >&4
      } 3>&1 | part "age" "$AGE" -R "$RECIPIENT" > "$PARTIAL"
    } 4>&1
  )" || return 1
  [[ "$READ" =~ bytes\ ([1-9][0-9]*) ]] || { log "$what: nothing was read back"; return 1; }
  count="${BASH_REMATCH[1]}"; pieces=$(((count + 65535) / 65536))
  [ "$(head -c 21 "$PARTIAL")" = age-encryption.org/v1 ] || { log "$what: the result is not an encrypted file"; return 1; }
  [ "$(stat -c %s "$PARTIAL")" -gt $((count + 16 + 16 * pieces)) ] || { log "$what: the encrypted file is too short"; return 1; }
}
keep() {  # keep NAME SHA256: PARTIAL becomes the file NAME, and never replaces one; SHA256 is that of the readable file
  local note="$SUMS/.new-$COMMAND" sum
  sum="$(sha256sum < "$PARTIAL")" || return 1
  # First the note, then the file: a note without a file means nothing.
  { printf '%s %s\n' "$2" "${sum%% *}" > "$note" && sync "$note" && mv -fT "$note" "$SUMS/$1" && sync "$SUMS"; } || return 1
  sync "$PARTIAL" && [ ! -e "$PITR/$1" ] && mv -nT "$PARTIAL" "$PITR/$1" && [ ! -e "$PARTIAL" ] && sync "$PITR"
}

base() {
  local answer name
  start_pitr base
  wait_for_database || stop "no base was made: the database does not answer"
  # Safe to run every time, also on a database from before OP-01. Without a password it can log in only inside the container.
  "$VDOCKER" exec "$PG" psql -v ON_ERROR_STOP=1 -U postgres -d postgres -qAtc \
    "do \$\$ begin if not exists (select from pg_roles where rolname = 'vocuc_backup') then create role vocuc_backup login replication; end if; end \$\$" < /dev/null \
    || stop "no base was made: the role vocuc_backup cannot be made"
  # The segment that PostgreSQL writes now: the base starts in it, or in a later one.
  answer="$("$VDOCKER" exec "$PG" psql -U postgres -d postgres -qAtc \
    "select system_identifier || '-' || pg_walfile_name(pg_current_wal_lsn()) from pg_control_system()" < /dev/null)" || answer=""
  [[ "$answer" =~ ^[1-9][0-9]{0,19}-[0-9A-F]{24}$ ]] || stop "no base was made: the database does not say which WAL it writes"
  # shellcheck disable=SC2016  # runs in the container
  encrypt "the base backup" 'tar t | grep -cxE "backup_label|backup_manifest" | sed "s/^/parts /"' \
    bash -c 'set -o pipefail; timeout "$0" pg_basebackup -U vocuc_backup --format=tar --wal-method=fetch --checkpoint=fast -D - | zstd -qc' "$STEP_LIMIT" \
    || stop "no base was made: it failed, was cut off, or was not encrypted"
  [[ "$READ" == *"parts 2"* ]] || stop "no base was made: it is not a whole base backup"
  # The time of its end: from this base every later moment can be restored.
  name="base-${answer%-*}-$(date -u +%Y%m%dT%H%M%SZ)-${answer##*-}.tar.zst.age"
  keep "$name" - || stop "no base was made: $PITR/$name cannot be written"
  log "base $name, $(stat -c %s "$PITR/$name") bytes"
}

# One line for each waiting file: name, bytes, SHA-256, and the system identifier from the first page of a segment
# (a history has none, so there it is the one of the database). It also clears up after a killed archive_command:
# those files never got their final name, and PostgreSQL still has the original.
# shellcheck disable=SC2016  # runs in the container
WAITING='set -euo pipefail; export LC_ALL=C; shopt -s nullglob
  [ -e "$0" ] || exit 0
  cd "$0"; ls -A > /dev/null
  find . -maxdepth 1 -type f -name ".*.[0-9]*" -mmin +60 -delete
  system="$(pg_controldata -D "$PGDATA" | sed -n "s/^Database system identifier: *//p")"
  for f in *; do
    if [ ! -f "$f" ] || [ -L "$f" ]; then echo "$f 0 - -"; continue; fi
    sum="$(sha256sum < "$f")"; of="$system"
    if [[ "$f" =~ ^[0-9A-F]{24}$ ]]; then of="$(od -An -v -tu8 -j24 -N8 "$f")"; fi
    echo "$f $(stat -c %s "$f") ${sum%% *} ${of//[[:space:]]/}"
  done'
delete_old_pitr() {  # what is older than 3 days, collected or not, but never the newest base
  local listing name names=()
  find_newest_base
  listing="$(find "$PITR" -mindepth 1 -maxdepth 1 -type f -mmin "+$SERVER_KEEPS_MINUTES" -printf '%f\n')" || return 1
  if [ -n "$listing" ]; then mapfile -t names <<< "$listing"; fi
  for name in "${names[@]}"; do
    if ! is_pitr "$name" || [ "$name" = "$NEWEST" ]; then continue; fi
    rm -f -- "${PITR:?}/${name:?}" || return 1
    rm -f -- "${SUMS:?}/${name:?}" "${SUMS:?}/${name:?}.fetched" || return 1
  done
}
wal() {
  local list lines=() line file bytes sum system name known finished=() code=0 new=0
  start_pitr wal
  list="$("$VDOCKER" exec "$PG" timeout 600 bash -c "$WAITING" "$ARCHIVE" < /dev/null)" \
    || stop "the waiting files cannot be read; nothing was encrypted or deleted"
  if [ -n "$list" ]; then mapfile -t lines <<< "$list"; fi
  for line in "${lines[@]}"; do
    read -r file bytes sum system <<< "$line"
    if [[ "$file" =~ ^[0-9A-F]{24}(\.[0-9A-F]{8}\.backup|\.partial)$ ]]; then
      # No restore needs them: a label for people, and the unfinished end of the timeline before a restore. What that
      # holds up to the moment of the restore is also in the first segment of the new timeline.
      finished+=("$file"); continue
    fi
    if ! [[ "$file" =~ ^([0-9A-F]{24}|[0-9A-F]{8}\.history)$ && "$sum" =~ ^[0-9a-f]{64}$ && "$system" =~ ^[1-9][0-9]{0,19}$ ]] \
      || { [ "${#file}" = 24 ] && [ "$bytes" != "$SEGMENT_BYTES" ]; }; then
      log "wal: $file is not a WAL file of PostgreSQL; it stays in $ARCHIVE"; code=1; continue
    fi
    name="wal-$system-$file.zst.age"
    if [ -e "$PITR/$name" ]; then   # a run ended before it could delete the readable copy, or PostgreSQL sent the file twice
      known=""
      if [ -f "$SUMS/$name" ]; then read -r known _ < "$SUMS/$name" || known=""; fi
      if [ "$known" = "$sum" ]; then finished+=("$file"); continue; fi
      log "wal: $name exists with another content; the new one stays in $ARCHIVE"; code=1; continue
    fi
    if encrypt "$file" 'sha256sum | sed "s/^/sum /"' timeout 600 zstd -qc -- "$ARCHIVE/$file" \
      && [[ "$READ" == *"sum $sum"* ]] && keep "$name" "$sum"; then
      finished+=("$file"); new=$((new + 1))
    else
      log "wal: $file is not encrypted; the readable copy stays, and the next run tries again"; code=1
      rm -f -- "${PARTIAL:?}"
    fi
  done
  # shellcheck disable=SC2016  # runs in the container
  if [ "${#finished[@]}" -gt 0 ]; then   # only what is encrypted, checked and synced, or what no restore needs
    printf '%s\0' "${finished[@]}" | "$VDOCKER" exec -i "$PG" bash -c 'cd "$0" && xargs -0 rm -f --' "$ARCHIVE" \
      || { log "wal: the readable copies of the encrypted files cannot be deleted"; code=1; }
  fi
  [ "$code" = 0 ] || exit 1   # while something is wrong, nothing old is deleted
  delete_old_pitr || stop "old files cannot be deleted"
  [ "$new" = 0 ] || echo "vocuc-backup: $new WAL files encrypted" >&2
}

# ---- vocuc-backup serve --------------------------------------------------------------------------
# What comes from the other side is compared as a whole with a fixed pattern, and never run or expanded.
deny() { echo "vocuc-backup: only 'list', 'list-wal' and 'get <name>'" >&2; exit 2; }
list_pitr() {  # the sum is from the day when the file was made, so the other side notices a file that was damaged since
  local listing lines=() line name sum
  listing="$(find "$PITR" -mindepth 1 -maxdepth 1 -type f -printf '%f %s\n' | sort)" || { echo "vocuc-backup: $PITR cannot be read" >&2; exit 1; }
  if [ -n "$listing" ]; then mapfile -t lines <<< "$listing"; fi
  for line in "${lines[@]}"; do
    name="${line% *}"
    is_pitr "$name" || continue
    sum=""
    if [ -f "$SUMS/$name" ]; then read -r _ sum < "$SUMS/$name" || sum=""; fi
    if [[ ! "$sum" =~ ^[0-9a-f]{64}$ ]] && ! sum="$(sha256sum < "$PITR/$name")"; then
      [ -e "$PITR/$name" ] || continue   # it has just become 3 days old
      echo "vocuc-backup: $name cannot be read" >&2; exit 1
    fi
    printf '%s %s %s\n' "$name" "${line##* }" "${sum%% *}"
  done
  { now > "$ASKED.new.$$" && mv -fT "$ASKED.new.$$" "$ASKED"; } || echo "vocuc-backup: the collection cannot be noted" >&2
}
serve() {
  local request="${SSH_ORIGINAL_COMMAND-}" name sum size
  case "$request" in
    list)
      find_backups
      for name in "${BACKUPS[@]}"; do
        if sum="$(sha256sum < "$FILES/$name")" && size="$(stat -c %s "$FILES/$name")"; then
          printf '%s %s %s\n' "$name" "$size" "${sum%% *}"
        elif [ -e "$FILES/$name" ]; then   # otherwise a new backup has just pushed it out
          echo "vocuc-backup: $name cannot be read" >&2; exit 1
        fi
      done
      ;;
    list-wal) list_pitr ;;
    "get "*)
      name="${request#get }"
      if is_pitr "$name"; then
        cat -- "$PITR/$name" || exit 1
        : > "$SUMS/$name.fetched" || echo "vocuc-backup: the collection cannot be noted" >&2
        return 0
      fi
      is_backup "$name" || deny
      cat -- "$FILES/$name" || exit 1
      # The file has arrived, so this is no failure for the second machine; `status` will show it.
      printf '%s %s\n' "$(now)" "$name" >> "$FETCHED" || echo "vocuc-backup: the collection cannot be noted" >&2
      ;;
    *) deny ;;
  esac
}

# ---- vocuc-backup status -------------------------------------------------------------------------
report() {  # report WHAT NAME TIME LIMIT: one line; 1 if TIME is longer ago than LIMIT seconds
  local seconds age
  if ! seconds="$(date -u -d "$3" +%s 2> /dev/null)"; then echo "$1: $2 has no valid time"; return 1; fi
  age=$(($(date -u +%s) - seconds))
  if [ "$age" -lt 0 ]; then echo "$1: $2 is in the future: PROBLEM, check the clock of this machine"; return 1; fi
  if [ "$age" -gt "$4" ]; then
    echo "$1: $2, $((age / 3600)) hours ago: PROBLEM, more than $(($4 / 3600)) hours"; return 1
  fi
  echo "$1: $2, $((age / 3600)) hours ago: ok"
}
status() {
  local code=0 name last=""
  find_backups
  if [ "${#BACKUPS[@]}" = 0 ]; then
    echo "newest backup: PROBLEM, there is none"; code=1
  else
    name="${BACKUPS[-1]}"
    report "newest backup" "$name" "${name:6:4}-${name:10:2}-${name:12:2}T${name:15:2}:${name:17:2}:${name:19:2}Z" "$BACKUP_MAX_AGE" || code=1
  fi
  if [ -f "$FETCHED" ]; then last="$(tail -n 1 "$FETCHED")"; fi
  if [[ "$last" =~ ^([0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}Z)\ (vocuc-[0-9TZ]+\.dump\.age)$ ]]; then
    report "last collection" "${BASH_REMATCH[2]}" "${BASH_REMATCH[1]}" "$FETCH_MAX_AGE" || code=1
  else
    echo "last collection: PROBLEM, the second machine has collected nothing yet"; code=1
  fi
  return "$code"
}

# ---- vocuc-backup wal-status ---------------------------------------------------------------------
# In the archive folder, and in pg_wal what PostgreSQL could not put there. A file may disappear meanwhile.
# shellcheck disable=SC2016  # runs in the container
WAITING_BYTES='set -euo pipefail; shopt -s nullglob
  cd "$PGDATA/pg_wal/archive_status"; ready=(*.ready); sum=$((${#ready[@]} * $1))
  if [ -e "$0" ]; then
    cd "$0"; ls > /dev/null
    for f in *; do if size="$(stat -c %s "$f" 2> /dev/null)"; then sum=$((sum + size)); fi; done
  fi
  echo "$sum"'
collection_status() {  # a quiet database makes no files, so it counts that the second machine asks and takes what there is
  local time="" seconds age name listing late=0
  if [ -f "$ASKED" ]; then time="$(cat "$ASKED")" || time=""; fi
  if ! [[ "$time" =~ ^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9:]{8}Z$ ]] || ! seconds="$(date -u -d "$time" +%s 2> /dev/null)"; then
    echo "last WAL collection: PROBLEM, the second machine has not asked yet"; return 1
  fi
  age=$(($(date -u +%s) - seconds))
  if [ "$age" -lt 0 ]; then echo "last WAL collection: $time is in the future: PROBLEM, check the clock of this machine"; return 1; fi
  if [ "$age" -gt "$ASKED_MAX_AGE" ]; then echo "last WAL collection: $time, $((age / 60)) minutes ago: PROBLEM, more than 30 minutes"; return 1; fi
  listing="$(find "$PITR" -mindepth 1 -maxdepth 1 -type f -mmin +30 -printf '%f\n')" || { echo "last WAL collection: PROBLEM, $PITR cannot be read"; return 1; }
  while IFS= read -r name; do
    if [[ "$name" =~ $WAL_NAME ]] && [ ! -e "$SUMS/$name.fetched" ]; then late=$((late + 1)); fi
  done <<< "$listing"
  if [ "$late" -gt 0 ]; then echo "last WAL collection: $time: PROBLEM, but $late files older than 30 minutes were never collected"; return 1; fi
  echo "last WAL collection: $time, $((age / 60)) minutes ago: ok"
}
wal_status() {
  local code=0 waiting
  find_newest_base
  if [ -z "$NEWEST" ]; then
    echo "newest base: PROBLEM, there is none"; code=1
  else
    report "newest base" "$NEWEST" "${STAMP:0:4}-${STAMP:4:2}-${STAMP:6:2}T${STAMP:9:2}:${STAMP:11:2}:${STAMP:13:2}Z" "$BACKUP_MAX_AGE" || code=1
  fi
  collection_status || code=1
  waiting="$("$VDOCKER" exec "$PG" bash -c "$WAITING_BYTES" "$ARCHIVE" "$SEGMENT_BYTES" < /dev/null)" || waiting=""
  if ! [[ "$waiting" =~ ^[0-9]+$ ]]; then
    echo "waiting WAL: PROBLEM, it cannot be read"; code=1
  elif [ "$waiting" -ge "$WAITING_MAX" ]; then
    echo "waiting WAL: $((waiting / 1000000)) MB: PROBLEM, 1 GB or more; the disk fills"; code=1
  else
    echo "waiting WAL: $((waiting / 1000000)) MB: ok"
  fi
  return "$code"
}

case "$#:${1-}" in
  0:) backup ;;
  1:base) base ;;
  1:wal) wal ;;
  1:serve) serve ;;
  1:status) status ;;
  1:wal-status) wal_status ;;
  *) usage ;;
esac
