#!/usr/bin/env bash
# Collects the encrypted backups from the server, on the second machine (M0-36). How to use it:
# deploy/backup/README.md. The settings come from the environment: VOCUC_FETCH_FROM (user@host),
# VOCUC_FETCH_PORT (22), VOCUC_FETCH_KEY, VOCUC_FETCH_KNOWN_HOSTS, VOCUC_FETCH_DIR.
#
# The rule behind this script: the server may be in the hands of an intruder, and can send anything, for as
# long as it likes. So every answer has a limit in bytes and in time, no text of the server is used before a
# fixed pattern has matched all of it, and a file counts only when size, SHA-256 and first line are right.
# Exit 1 if anything was wrong; what was right is stored all the same.
set -euo pipefail
umask 077
export LC_ALL=C   # [0-9] means these ten signs and nothing else, and files sort by their bytes

say() { printf 'vocuc-fetch: %s\n' "$*" >&2; }
die() { say "$*"; exit 1; }
FAILED=no
problem() { say "PROBLEM: $*"; FAILED=yes; }

FROM="${VOCUC_FETCH_FROM:-}"; PORT="${VOCUC_FETCH_PORT:-22}"; DIR="${VOCUC_FETCH_DIR:-}"
KEY="${VOCUC_FETCH_KEY:-}"; KNOWN_HOSTS="${VOCUC_FETCH_KNOWN_HOSTS:-}"

LIST_LINES=1000
LIST_BYTES=200000          # a correct line has at most 123 bytes
LIST_SECONDS=600           # the server reads all its backups for the checksums
FILE_SECONDS=3600
RUN_SECONDS=$((4 * 3600))  # for everything together
SPARE_BYTES=5000000000     # stays free on the disk
DAYS=14; WEEKS=8; MONTHS=12
SILENCE=$((48 * 3600))
HEADER=age-encryption.org/v1

NAME='^vocuc-([0-9]{8})T([0-9]{6})Z\.dump\.age$'
# No leading zero in the size: bash would read an octal number.
LINE='^(vocuc-[0-9]{8}T[0-9]{6}Z\.dump\.age) ([1-9][0-9]{0,14}) ([0-9a-f]{64})$'

# ---- settings ------------------------------------------------------------------------------------
[[ "$FROM" =~ ^[A-Za-z0-9_][A-Za-z0-9._-]*@[A-Za-z0-9][A-Za-z0-9.:-]*$ ]] || die "VOCUC_FETCH_FROM must be user@host"
[[ "$PORT" =~ ^[1-9][0-9]{0,4}$ && "$PORT" -le 65535 ]] || die "VOCUC_FETCH_PORT must be a number from 1 to 65535"
# ssh gives spaces, % and ~ in these paths a meaning of their own.
[[ "$KEY" =~ ^/[A-Za-z0-9._/-]+$ && -f "$KEY" && -r "$KEY" ]] || die "VOCUC_FETCH_KEY must be the full path of the ssh key"
[[ "$KNOWN_HOSTS" =~ ^/[A-Za-z0-9._/-]+$ && -f "$KNOWN_HOSTS" && -r "$KNOWN_HOSTS" ]] \
  || die "VOCUC_FETCH_KNOWN_HOSTS must be the full path of the file with the server's host key"
[[ "$DIR" == /* && -d "$DIR" && -w "$DIR" ]] || die "VOCUC_FETCH_DIR must be the full path of a folder that this user can write to"

# Only the given files, no question, no new host key, nothing forwarded; a dead connection ends after a minute.
SSH=(ssh -F /dev/null -T -i "$KEY"
  -o BatchMode=yes -o IdentitiesOnly=yes -o IdentityAgent=none -o PreferredAuthentications=publickey
  -o StrictHostKeyChecking=yes -o "UserKnownHostsFile=$KNOWN_HOSTS" -o GlobalKnownHostsFile=/dev/null -o UpdateHostKeys=no
  -o ConnectTimeout=20 -o ServerAliveInterval=15 -o ServerAliveCountMax=4
  -o ControlPath=none -o ForwardAgent=no -o ForwardX11=no -o ClearAllForwardings=yes -o LogLevel=ERROR
  -p "$PORT" -- "$FROM")

# ---- the server ----------------------------------------------------------------------------------
show_errors() {  # what ssh and the server write to stderr: the start of it, printable and marked; the rest is dropped
  local line
  { head -c 2000; cat > /dev/null; } | tr -cd ' -~\n' | while IFS= read -r line || [ -n "$line" ]; do
    say "from ssh: $line"
  done
}
ask() {  # ask SECONDS BYTES COMMAND: the answer of the server, cut off after so many seconds or bytes
  { timeout --foreground -k 10 "$1" "${SSH[@]}" "$3" < /dev/null 2>&1 >&3 | show_errors; } 3>&1 | head -c "$2"
}

# ---- names and dates -----------------------------------------------------------------------------
read_name() {  # read_name NAME -> TIME, DAY, WEEK (from Monday), MONTH as numbers; 1 if it is no name with a real date
  local date time all
  [[ "$1" =~ $NAME ]] || return 1
  date="${BASH_REMATCH[1]}"; time="${BASH_REMATCH[2]}"
  all="$(date -u -d "${date:0:4}-${date:4:2}-${date:6:2} ${time:0:2}:${time:2:2}:${time:4:2}" '+%Y%m%dT%H%M%S %s' 2> /dev/null)" || return 1
  [[ "$all" =~ ^${date}T${time}\ ([1-9][0-9]*)$ ]] || return 1
  TIME="${BASH_REMATCH[1]}"
  DAY=$((TIME / 86400))
  WEEK=$(((DAY + 3) / 7))   # day 0, 1970-01-01, was a Thursday
  MONTH=$((10#${date:0:4} * 12 + 10#${date:4:2}))
}
find_stored() {  # -> STORED, oldest first; everything with another name belongs to somebody else
  local file
  STORED=()
  for file in "$DIR"/vocuc-*.dump.age; do
    if [ -f "$file" ] && [ ! -L "$file" ] && read_name "${file##*/}"; then STORED+=("${file##*/}"); fi
  done
}

# ---- one file ------------------------------------------------------------------------------------
PART=""
# shellcheck disable=SC2317,SC2329  # called by the trap
clean_up() { [ -z "$PART" ] || rm -f -- "${PART:?}"; }

is_good() {  # is_good FILE SIZE SHA256
  local size sum start
  size="$(stat -c %s -- "$1")" || return 1
  [ "$size" = "$2" ] || return 1
  { start="$(head -c "${#HEADER}" -- "$1")"; } 2> /dev/null || return 1
  [ "$start" = "$HEADER" ] || return 1
  sum="$(sha256sum < "$1")" || return 1
  [ "${sum%% *}" = "$3" ]
}
put_in_place() {  # put_in_place NAME: never replaces a file
  chmod 400 -- "$PART" && sync -- "$PART" && mv -nT -- "$PART" "$DIR/$1" || return 1
  [ ! -e "$PART" ] || return 1   # older versions of mv do not say that they did nothing
  sync -- "$DIR"
}
collect() {  # collect NAME SIZE SHA256: stores the file, or changes nothing; its arguments have matched LINE
  local name="$1" size="$2" sum="$3" free seconds code=0
  free="$(df --output=avail -B1 -- "$DIR" | tail -n 1)" || free=""
  free="${free//[[:space:]]/}"
  [[ "$free" =~ ^(0|[1-9][0-9]{0,17})$ ]] || { problem "the free disk space is unknown"; return 1; }
  if [ $((size + SPARE_BYTES)) -gt "$free" ]; then
    problem "$name is not stored: it has $size bytes, only $free are free, and $SPARE_BYTES must stay free"; return 1
  fi
  seconds=$((RUN_SECONDS - SECONDS))
  [ "$seconds" -gt 0 ] || { problem "$name is not collected: this run has taken too long"; return 1; }
  [ "$seconds" -lt "$FILE_SECONDS" ] || seconds=$FILE_SECONDS

  PART="$(mktemp -- "$DIR/.vocuc-partial.XXXXXXXXXX")" || { PART=""; problem "$DIR cannot be written"; return 1; }
  ask "$seconds" $((size + 1)) "get $name" > "$PART" || code=$?
  if [ "$code" != 0 ]; then
    problem "$name is not stored: it did not arrive as announced (exit $code; 124 means too slow, 255 no connection)"
  elif ! is_good "$PART" "$size" "$sum"; then
    problem "$name is not stored: it is not the encrypted file that the server announced"; code=1
  elif ! put_in_place "$name"; then
    problem "$name cannot be written to $DIR"; code=1
  else
    say "stored $name, $size bytes"
  fi
  rm -f -- "${PART:?}"
  PART=""
  return "$code"
}

# ---- what is kept --------------------------------------------------------------------------------
thin_out() {  # keeps the last 14 days, and the first file of each of the last 8 weeks and of the last 12 months
  local name keep last_week="" last_month=""
  find_stored
  for name in "${STORED[@]}"; do
    read_name "$name"; keep=no
    if [ $((TODAY - DAY)) -lt "$DAYS" ]; then keep=yes; fi
    if [ $((THIS_WEEK - WEEK)) -lt "$WEEKS" ] && [ "$WEEK" != "$last_week" ]; then keep=yes; fi
    if [ $((THIS_MONTH - MONTH)) -lt "$MONTHS" ] && [ "$MONTH" != "$last_month" ]; then keep=yes; fi
    last_week="$WEEK"; last_month="$MONTH"   # sorted by time: the next file of this week is not its first
    [ $keep = no ] || continue
    if rm -f -- "${DIR:?}/${name:?}"; then say "deleted $name, no longer needed"; else problem "$name cannot be deleted"; fi
  done
}

# ---- start ---------------------------------------------------------------------------------------
exec 9< "$DIR"
flock -n 9 || die "another run is working"
trap clean_up EXIT
trap 'exit 130' INT
trap 'exit 143' TERM HUP
rm -f -- "${DIR:?}"/.vocuc-partial.*   # of a killed run

code=0
list="$(ask "$LIST_SECONDS" "$LIST_BYTES" list | head -n $((LIST_LINES + 1)))" || code=$?
[ "$code" = 0 ] || problem "the server gave no complete list (exit $code; 124 means too slow, 255 no connection)"
lines=()
if [ -n "$list" ]; then mapfile -t lines <<< "$list"; fi
if [ "${#lines[@]}" -gt "$LIST_LINES" ]; then
  problem "the list has more than $LIST_LINES lines; the rest is not read"
  lines=("${lines[@]:0:LIST_LINES}")
fi

today="$(date -u +%Y%m%dT%H%M%SZ)"   # after the list: it can hold a file of the last second
read_name "vocuc-$today.dump.age" || die "the date of this machine cannot be read"
TODAY="$DAY"; THIS_WEEK="$WEEK"; THIS_MONTH="$MONTH"

declare -A have=()   # the days that have a file; the keys are numbers that read_name has worked out
find_stored
for name in "${STORED[@]}"; do read_name "$name"; have[$DAY]=yes; done

wrong=0; new=0
for line in "${lines[@]}"; do
  if [[ "$line" =~ $LINE ]]; then
    name="${BASH_REMATCH[1]}"; size="${BASH_REMATCH[2]}"; sum="${BASH_REMATCH[3]}"
  else
    wrong=$((wrong + 1)); continue
  fi
  if ! read_name "$name"; then wrong=$((wrong + 1)); continue; fi
  if [ "$DAY" -gt "$TODAY" ]; then problem "$name is not collected: its date is after today"; continue; fi
  if [ $((TODAY - DAY)) -ge "$DAYS" ] || [ -n "${have[$DAY]:-}" ]; then continue; fi
  if collect "$name" "$size" "$sum"; then have[$DAY]=yes; new=$((new + 1)); fi
done
[ "$wrong" = 0 ] || problem "$wrong lines of the list are not '<name> <bytes> <sha256>' with a real date"

if [ "$new" -gt 0 ]; then thin_out; fi

# Silence is an error, whatever the server says. A file with a time after tomorrow proves nothing.
find_stored
now="$(date -u +%s)"; newest=0
for name in "${STORED[@]}"; do
  read_name "$name"
  if [ "$TIME" -gt "$newest" ] && [ "$TIME" -le $((now + 86400)) ]; then newest="$TIME"; fi
done
if [ "$newest" = 0 ]; then
  problem "no backup is stored, so there is none of the last 48 hours"
elif [ $((now - newest)) -gt "$SILENCE" ]; then
  problem "the newest stored backup is $(((now - newest) / 3600)) hours old, more than 48"
fi
[ "$FAILED" = no ] || exit 1
say "all good: ${#STORED[@]} backups stored, $new of them new"
