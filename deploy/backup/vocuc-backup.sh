#!/usr/bin/env bash
# Daily encrypted backup of the database, on the server (M0-36). How to use it: deploy/backup/README.md.
#   vocuc-backup          makes one backup in ~/vocuc/backup/files, and keeps the 14 newest
#   vocuc-backup serve    answers the second machine; the only command that its ssh key may run
#   vocuc-backup status   the newest backup and the last collection; exit 1 if one of them is too old
#
# This machine holds only the public key: it can make backups, but not read them. The dump goes from pg_dump
# to age through pipes, so it is never on a disk unencrypted, whenever this script is killed.
set -euo pipefail
umask 077
export LC_ALL=C   # [0-9] means these ten signs and nothing else, and files sort by their bytes

usage() { echo "usage: vocuc-backup [serve | status]" >&2; exit 2; }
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

# ---- vocuc-backup serve --------------------------------------------------------------------------
# What comes from the other side is compared as a whole with a fixed pattern, and never run or expanded.
deny() { echo "vocuc-backup: only 'list' and 'get <name>'" >&2; exit 2; }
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
    "get "*)
      name="${request#get }"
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

case "$#:${1-}" in
  0:) backup ;;
  1:serve) serve ;;
  1:status) status ;;
  *) usage ;;
esac
