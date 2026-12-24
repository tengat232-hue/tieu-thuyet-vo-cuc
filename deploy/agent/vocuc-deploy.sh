#!/usr/bin/env bash
# Pull-based deploy agent (ADR-046, M0-22). How to use it: deploy/README.md.
#   vocuc-deploy              installs the newest release: the api and web images of one commit
#   vocuc-deploy --rollback   goes back to the release before
# Runs as an ordinary user, on that user's rootless Docker engine, from a systemd user unit.
# Nothing pushes into the server: it only pulls public images from GHCR.
#
# The rule behind the order of the steps: this script can be killed between any two of them. state.env
# names one complete, proven state (two images and the saved copies of .env and compose.yml) and changes
# in one rename, after the containers are healthy. While `in-progress` exists the containers can be a
# mixture, so the next start starts all of them again from one complete state.
#
# The output of Compose is never shown: it can quote a line or a value of .env.
set -euo pipefail

die() { echo "vocuc-deploy: $*" >&2; exit 1; }
[ "$(id -u)" -ne 0 ] || die "do not run as root"
umask 077
case "$#:${1:-}" in
  0:) MODE=deploy ;;
  1:--rollback) MODE=rollback ;;
  *) die "usage: vocuc-deploy [--rollback]" ;;
esac

# Compose prefers variables of the calling shell to the env files, and cosign takes any of its options
# from COSIGN_…: nothing of that may change what is started or what counts as a proof.
while IFS= read -r name; do
  case "$name" in VOCUC_* | API_PORT | WEB_PORT | COMPOSE_* | DOCKER_* | COSIGN_* | SIGSTORE_* | TUF_*) unset "$name" ;; esac
done < <(compgen -e)

BASE="$HOME/vocuc"
ROOT="$BASE/prod"
COSIGN="$BASE/bin/cosign"
SAVED="$ROOT/saved"              # <SHA-256>.env and <SHA-256>.yml, never changed
DUMPS="$ROOT/dumps"
STATE="$ROOT/state.env"          # the release and the configuration in use
CANDIDATE="$ROOT/.candidate.env" # the same lines for the release that is being tried
HISTORY="$ROOT/history"          # <UTC time> <revision> <api image> <web image> <SHA-256 of compose.yml>
BAD="$ROOT/bad-releases"         # <UTC time> <revision> <api image> <web image>
NOT_APPLIED="$ROOT/not-applied"  # <api image> <web image> <SHA-256 of .env> <SHA-256 of compose.yml>
IN_PROGRESS="$ROOT/in-progress"
LOG="$ROOT/deploy.log"

SERVICES="postgres api worker web"
TOOL=vocuc-agent-tool            # the container of `vocuc check` and `vocuc migrate`
KEEP_RELEASES=5
SPARE_BYTES=5000000000           # stays free on the disk after a dump

SOURCE=tengat232-hue/tieu-thuyet-vo-cuc
SIGNER="https://github.com/$SOURCE/.github/workflows/release.yml@refs/heads/main"
COSIGN_WANTED=v3.1.7

IMAGE='^[a-z0-9][a-z0-9._:/-]*@sha256:[0-9a-z]+$'
CHECKSUM='^[0-9a-f]{64}$'
REVISION='^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$'

now() { date -u +%Y-%m-%dT%H:%M:%SZ; }
say() { printf '%s\n' "$*"; }    # only the journal, for what every start repeats
log() {
  local line
  line="$(now) $*"
  printf '%s\n' "$line"
  # A full disk must not stop the way back.
  printf '%s\n' "$line" >> "$LOG" || say "deploy.log cannot be written"
}

conf() {  # conf NAME DEFAULT: one value of agent.conf, which is read and never executed
  local value
  value="$(sed -n "s/^[[:space:]]*$1=//p" "$ROOT/agent.conf" | tail -n 1)"
  value="${value%%[[:space:]]#*}"
  value="${value%"${value##*[![:space:]]}"}"
  value="${value#[\"\']}"; value="${value%[\"\']}"
  printf '%s' "${value:-$2}"
}

engine() { timeout -k 10 "$STEP_TIMEOUT" "$BASE/bin/vdocker" "$@"; }
compose() {  # compose ENV_SHA256 COMPOSE_SHA256 IMAGES_FILE ARGUMENTS...: always from saved copies
  local env="$SAVED/$1.env" file="$SAVED/$2.yml" images="$3"
  shift 3
  engine compose --project-name vocuc --project-directory "$ROOT" --profile tools \
    -f "$file" --env-file "$env" --env-file "$images" "$@"
}

checksum() {  # of a file; empty if it cannot be read
  local sum
  if sum="$(sha256sum 2> /dev/null < "$1")"; then printf '%s' "${sum%% *}"; fi
} 2> /dev/null

replace() {  # replace FILE CONTENT: completely or not at all, also after a power cut
  printf '%s\n' "$2" > "$1.new" && chmod 600 "$1.new" && sync "$1.new" && mv -f "$1.new" "$1" && sync "$ROOT"
}
append() {  # append FILE LINE
  local before=""
  [ ! -s "$1" ] || before="$(cat "$1")"$'\n' || return 1
  replace "$1" "$before$2"
}

# ---- the state ---------------------------------------------------------------------------------
# U_… is what is in use, N_… is what this run tries.
state_value() { sed -n "s/^$1=//p" "$STATE" | tail -n 1; }
load_state() {  # IN_USE=yes only if state.env names all four parts and the copies are intact
  IN_USE=no; U_API=""; U_WEB=""; U_ENV=""; U_YML=""; U_REV=""
  [ -f "$STATE" ] || return 0
  U_API="$(state_value VOCUC_API_IMAGE)"; U_WEB="$(state_value VOCUC_WEB_IMAGE)"
  U_ENV="$(state_value VOCUC_ENV_SHA256)"; U_YML="$(state_value VOCUC_COMPOSE_SHA256)"
  U_REV="$(state_value VOCUC_REVISION)"
  [[ "$U_API" =~ $IMAGE && "$U_WEB" =~ $IMAGE && "$U_ENV" =~ $CHECKSUM && "$U_YML" =~ $CHECKSUM ]] || return 0
  [[ "$U_REV" =~ $REVISION ]] || U_REV=unknown
  if [ "$(checksum "$SAVED/$U_ENV.env")" = "$U_ENV" ] && [ "$(checksum "$SAVED/$U_YML.yml")" = "$U_YML" ]; then
    IN_USE=yes
  else
    log "state.env names a saved copy that is missing or damaged; this counts as a first deploy"
  fi
}
write_candidate() {
  replace "$CANDIDATE" "VOCUC_API_IMAGE=$N_API
VOCUC_WEB_IMAGE=$N_WEB
VOCUC_ENV_SHA256=$N_ENV
VOCUC_COMPOSE_SHA256=$N_YML
VOCUC_REVISION=$N_REV"
}

is_bad() { [ -f "$BAD" ] && awk -v a="$1" -v w="$2" '$3 == a && $4 == w { found = 1 } END { exit !found }' "$BAD"; }
mark_bad() { is_bad "$2" "$3" || append "$BAD" "$(now) $1 $2 $3"; }   # mark_bad REVISION API WEB
is_not_applied() { [ -f "$NOT_APPLIED" ] && grep -qxF -- "$*" "$NOT_APPLIED"; }
mark_not_applied() { is_not_applied "$@" || append "$NOT_APPLIED" "$*"; }

record_history() {  # adds what is in use, unless the last line says the same
  local last=""
  [ ! -s "$HISTORY" ] || last="$(tail -n 1 "$HISTORY")"
  [ "${last#* }" = "$U_REV $U_API $U_WEB $U_YML" ] || append "$HISTORY" "$(now) $U_REV $U_API $U_WEB $U_YML"
}

# ---- starting containers -----------------------------------------------------------------------
up() {  # up ENV_SHA256 COMPOSE_SHA256 IMAGES_FILE SERVICE...
  local env="$1" yml="$2" images="$3"
  shift 3
  compose "$env" "$yml" "$images" up -d --wait --wait-timeout "$WAIT_TIMEOUT" "$@" > /dev/null 2>&1 && return 0
  log "not healthy within ${WAIT_TIMEOUT}s: $*"
  return 1
}
start_candidate() {  # web is not replaced before the api is healthy
  up "$N_ENV" "$N_YML" "$CANDIDATE" postgres \
    && up "$N_ENV" "$N_YML" "$CANDIDATE" api worker \
    && up "$N_ENV" "$N_YML" "$CANDIDATE" web
}
start_in_use() {  # every service again from state.env, also if one of them fails
  local services failed=no
  replace "$IN_PROGRESS" "$(now) $U_REV" || log "in-progress cannot be written"
  for services in postgres "api worker" web; do
    # shellcheck disable=SC2086  # a list
    up "$U_ENV" "$U_YML" "$STATE" $services || failed=yes
  done
  if [ $failed = yes ]; then
    log "release $U_REV did not become healthy again: manual action needed (deploy/README.md)"
    return 1
  fi
  if record_history && rm -f "$IN_PROGRESS"; then log "release $U_REV runs with its own configuration"; return 0; fi
  log "the files in $ROOT cannot be written: manual action needed"
  return 1
}
all_running() {
  local running service
  [ "$IN_USE" = yes ] || return 1
  running="$(compose "$U_ENV" "$U_YML" "$STATE" ps --services --status running 2> /dev/null)" || return 1
  for service in $SERVICES; do grep -qx "$service" <<< "$running" || return 1; done
}
settle() {  # before a run ends without a new release: never leave a mixture, or less than there was
  [ "$IN_USE" = yes ] || return 0
  if [ -e "$IN_PROGRESS" ] || { [ "$RAN" = yes ] && ! all_running; }; then start_in_use || return 1; fi
}
refuse() {  # before the first container is replaced; tried again at the next start
  log "$*"
  if settle; then log "stopped; what was running still runs"; fi
  exit 1
}

# shellcheck disable=SC2317,SC2329  # called by the trap
report() {  # the last lines of every run
  local code=$?
  trap - EXIT
  load_state
  if [ "$IN_USE" = yes ]; then
    [ "$(checksum "$ROOT/.env")" = "$U_ENV" ] || say "the live .env is not in use"
    [ "$(checksum "$ROOT/compose.yml")" = "$U_YML" ] || say "the live compose.yml is not in use"
  fi
  exit "$code"
}

# ---- the steps of a deploy ---------------------------------------------------------------------
save_live() {  # save_live FILE TYPE: copies a live file to saved/, SUM is its name there
  local new="$SAVED/.new.$2"
  SUM=""
  { [ -f "$ROOT/$1" ] && install -m 600 -- "$ROOT/$1" "$new"; } || return 1
  SUM="$(checksum "$new")"
  [[ "$SUM" =~ $CHECKSUM ]] || return 1
  if [ "$(checksum "$SAVED/$SUM.$2")" = "$SUM" ]; then rm -f "$new"; else sync "$new" && mv -f "$new" "$SAVED/$SUM.$2" && sync "$SAVED"; fi
}

digest_of() {  # digest_of TAG IN_USE: the repo@sha256:… that the pulled tag stands for
  local all repo="${1%:*}"
  all="$(engine image inspect --format '{{range .RepoDigests}}{{println .}}{{end}}' "$1" 2> /dev/null)" || return 1
  # The same image can have several digests: then the one in use is no new release.
  if [ -n "$2" ] && grep -qxF -- "$2" <<< "$all"; then printf '%s' "$2"; return 0; fi
  awk -v prefix="$repo@sha256:" 'index($0, prefix) == 1 && !done { printf "%s", $0; done = 1 }' <<< "$all"
}
revision_of() { engine image inspect --format '{{index .Config.Labels "org.opencontainers.image.revision"}}' "$1" 2> /dev/null; }

fetch() {  # the newest release -> N_API, N_WEB, N_REV; 1 if there is none to install now
  local ref other
  for ref in "$IMAGE_API" "$IMAGE_WEB"; do
    if ! engine pull -q "$ref" > /dev/null 2>&1; then
      say "pull of $ref failed (no network, no such image yet, or the GHCR package is not public)"; return 1
    fi
  done
  { N_API="$(digest_of "$IMAGE_API" "$U_API")" && N_WEB="$(digest_of "$IMAGE_WEB" "$U_WEB")" \
    && N_REV="$(revision_of "$N_API")" && other="$(revision_of "$N_WEB")"; } || refuse "the pulled images cannot be read"
  [[ "$N_API" =~ $IMAGE && "$N_WEB" =~ $IMAGE ]] || refuse "the pulled images have no digest"
  if [ "$N_REV" != "$other" ]; then say "api and web are not from the same commit yet"; return 1; fi
  [[ "$N_REV" =~ $REVISION ]] || refuse "the pulled images do not say which commit they are from"
}
keep_by_digest() {  # some engines forget a digest when its tag moves on; then going back would need the network
  local image
  for image in "$N_API" "$N_WEB"; do engine pull -q "$image" > /dev/null 2>&1 || return 1; done
}

unproven() { log "origin not proven: $1: $2"; return 1; }
prove() {  # prove IMAGE: only exit 0 of cosign is a proof (#170)
  local out code=0
  { [ -f "$COSIGN" ] && [ -x "$COSIGN" ]; } || unproven "$1" "$COSIGN is not installed (deploy/README.md)" || return 1
  out="$(timeout -k 10 "$STEP_TIMEOUT" "$COSIGN" version 2>&1)" || code=$?
  out="$(awk '$1 == "GitVersion:" { print $2 }' <<< "$out")"
  { [ "$code" = 0 ] && [ "$out" = "$COSIGN_WANTED" ]; } \
    || unproven "$1" "cosign has the version '$(printable "$out")', not $COSIGN_WANTED" || return 1
  # Its own DOCKER_CONFIG: the package is public, and an old login of the user must not get in the way.
  out="$(DOCKER_CONFIG="$BASE/docker-cli" timeout -k 10 "$STEP_TIMEOUT" "$COSIGN" verify-attestation --type slsaprovenance1 \
    --certificate-oidc-issuer https://token.actions.githubusercontent.com \
    --certificate-identity "$SIGNER" \
    --certificate-github-workflow-repository "$SOURCE" \
    --certificate-github-workflow-ref refs/heads/main \
    "$1" 2>&1 > /dev/null)" || code=$?
  case "$code" in
    0) return 0 ;;
    124 | 137) unproven "$1" "cosign did not answer within ${STEP_TIMEOUT}s" ;;
    *) unproven "$1" "$(printable "$(grep -m 1 '^Error' <<< "$out" || tail -n 1 <<< "$out")") (cosign exit $code)" ;;
  esac
}
printable() { local text; text="$(LC_ALL=C tr -cd ' -~' <<< "$1")"; printf '%s' "${text:0:300}"; }

own_message() {  # own_message: the line of `vocuc` in OUTPUT, unless it holds a value of .env
  local line name value
  line="$(grep -m 1 -E '^(check|migrate) failed' <<< "$OUTPUT")" || { printf 'no message'; return 0; }
  while IFS='=' read -r name value; do
    value="${value%$'\r'}"; value="${value#[\"\']}"; value="${value%[\"\']}"
    case "$name" in *PASSWORD* | *SECRET* | *KEY* | *TOKEN* | *URL*)
      if [ -n "$value" ] && [[ "$line" == *"$value"* ]]; then printf 'message not shown, it holds a secret'; return 0; fi ;;
    esac
  done < "$SAVED/$N_ENV.env"
  printable "$line"
}
run_tool() {  # run_tool check|migrate: `vocuc` of the candidate; its output -> OUTPUT
  local code=0
  remove_tool
  OUTPUT="$(compose "$N_ENV" "$N_YML" "$CANDIDATE" run --rm --no-deps -T --name="$TOOL" migrate "$1" 2>&1 < /dev/null)" || code=$?
  [ "$code" = 0 ] || remove_tool
  return "$code"
}
remove_tool() {  # a run that was cut off can still work in the database, and hold locks there
  if engine rm -f "$TOOL" > /dev/null 2>&1; then return 0; fi   # there is nearly never one
}

in_postgres() {  # the running database; the limit inside ends the program there too, not only the client
  compose "$P_ENV" "$P_YML" "$P_IMAGES" exec -T postgres timeout "$STEP_TIMEOUT" "$@" 2> /dev/null
}
dump_database() {  # no good dump, no migration
  local size free name partial="$DUMPS/.partial"
  { mkdir -p "$DUMPS" && chmod 700 "$DUMPS" && rm -f "$partial"; } || { log "the folder dumps cannot be written"; return 1; }
  size="$(in_postgres psql -U postgres -d vocuc -Atc "select pg_database_size('vocuc')" < /dev/null)" || size=""
  free="$(df --output=avail -B1 "$DUMPS" | tail -n 1)" || free=""
  size="${size//[[:space:]]/}"; free="${free//[[:space:]]/}"
  [[ "$size" =~ ^[0-9]{1,18}$ && "$free" =~ ^[0-9]{1,18}$ ]] || { log "the size of the database or the free disk space is unknown"; return 1; }
  if [ "$free" -lt $((size + SPARE_BYTES)) ]; then
    log "not enough disk space for a dump: $free bytes free, $((size + SPARE_BYTES)) needed"; return 1
  fi
  name="$DUMPS/$(date -u +%Y%m%dT%H%M%SZ)-$N_REV.dump"
  # Read back completely: `pg_restore --list` reads only the start of the file.
  if : > "$partial" && chmod 600 "$partial" \
    && in_postgres pg_dump -U postgres -d vocuc -Fc < /dev/null > "$partial" \
    && [ -s "$partial" ] && in_postgres pg_restore -f /dev/null < "$partial" > /dev/null \
    && sync "$partial" && mv -f "$partial" "$name" && sync "$DUMPS"; then
    log "dump of the database before the migration: $name"
    return 0
  fi
  rm -f "$partial"
  log "the dump failed or cannot be read back"
  return 1
}
delete_old_dumps() {  # only files with the names that dump_database gives
  local all=("$DUMPS"/[0-9]*T[0-9]*Z-*.dump)
  [ "${#all[@]}" -le "$KEEP_DUMPS" ] || rm -f -- "${all[@]:0:${#all[@]}-KEEP_DUMPS}"
}

blame() {  # what is never tried again; written before the way back starts
  if [ "$CHANGED" = yes ]; then
    mark_not_applied "$N_API" "$N_WEB" "$N_ENV" "$N_YML" || return 1
    log "this release with this configuration is not tried again until one of them changes (not-applied)"
  elif [ "$FRESH" = yes ]; then
    mark_bad "$N_REV" "$N_API" "$N_WEB" || return 1
    log "release $N_REV is marked as bad (bad-releases)"
  fi
}
promote() {  # the candidate is healthy: from here on it is what is in use
  { sync "$CANDIDATE" && mv -f "$CANDIDATE" "$STATE" && sync "$ROOT"; } || return 1
  load_state
  [ "$IN_USE" = yes ] && record_history
}

warm() {  # the first readers must not wait for the pages
  local url page story failed=0
  url="$(sed -nE "s/^[[:space:]]*(export[[:space:]]+)?WEB_PORT[[:space:]]*=[[:space:]]*[\"']?([0-9]{1,5}).*/\2/p" "$SAVED/$U_ENV.env" | tail -n 1)"
  url="http://127.0.0.1:${url:-3000}"
  if ! page="$(curl -fsS --noproxy '*' --max-time 30 "$url/" 2> /dev/null)"; then log "warming the pages failed: no home page"; return 0; fi
  while IFS= read -r story; do
    [ -n "$story" ] || continue
    curl -fsS --noproxy '*' --max-time 30 -o /dev/null "$url$story" 2> /dev/null || failed=$((failed + 1))
  done < <(grep -oE 'href="/truyen/[a-z0-9-]+"' <<< "$page" | sed 's/^href="//; s/"$//' | awk '!seen[$0]++ && ++n <= 20')
  [ "$failed" = 0 ] || log "warming the pages failed for $failed stories"
}

clean_up() {  # our own old images and copies; everything else on this engine belongs to others
  local kept_images=" $U_API $U_WEB " kept_files=" $U_ENV.env $U_YML.yml " seen=" " count=0
  local api web yml file repo tag digest rows failed=0
  while read -r _ _ api web yml; do
    [ "$count" -lt "$KEEP_RELEASES" ] || break
    [[ "$seen" != *" $api,$web "* ]] || continue
    seen="$seen$api,$web "
    if is_bad "$api" "$web"; then continue; fi
    count=$((count + 1)); kept_images="$kept_images$api $web "; kept_files="$kept_files$yml.yml "
  done < <(tac "$HISTORY")

  for file in "$SAVED"/* "$SAVED"/.new.*; do
    if [ ! -f "$file" ] || [[ "$kept_files" == *" ${file##*/} "* ]]; then continue; fi
    rm -f -- "$file" || failed=$((failed + 1))
  done

  rows="$(engine image ls --no-trunc --digests --format '{{.Repository}} {{.Tag}} {{.Digest}}' 2> /dev/null)" || { log "clean up: no list of images"; return 0; }
  while read -r repo tag digest; do
    [ "$repo" = "${IMAGE_API%:*}" ] || [ "$repo" = "${IMAGE_WEB%:*}" ] || continue
    [[ "$kept_images" != *" $repo@$digest "* ]] || continue
    # By its tag if it has one: the digest alone would leave the tagged image on the disk.
    if [ "$tag" != "<none>" ]; then file="$repo:$tag"; elif [ "$digest" != "<none>" ]; then file="$repo@$digest"; else continue; fi
    engine image rm "$file" > /dev/null 2>&1 || failed=$((failed + 1))
  done <<< "$rows"
  [ "$failed" = 0 ] || log "clean up: $failed old images or copies could not be deleted"
}

# ---- vocuc-deploy ------------------------------------------------------------------------------
deploy() {
  # 1. From here on only copies of the live files.
  save_live .env env || refuse "the live .env cannot be copied"
  N_ENV="$SUM"
  save_live compose.yml yml || refuse "the live compose.yml cannot be copied"
  N_YML="$SUM"
  N_API="$IMAGE_API"; N_WEB="$IMAGE_WEB"; N_REV=none
  write_candidate || refuse "the files in $ROOT cannot be written"
  compose "$N_ENV" "$N_YML" "$CANDIDATE" config --quiet > /dev/null 2>&1 \
    || refuse "Compose cannot read the live .env and compose.yml (its message can hold a secret; deploy/README.md says how to see it)"

  # 2. and 3. What is there to do?
  if ! fetch; then settle || exit 1; exit 0; fi
  FRESH=yes; CHANGED=yes
  if [ "$IN_USE" = yes ]; then
    if [ "$N_API $N_WEB" != "$U_API $U_WEB" ] && is_bad "$N_API" "$N_WEB"; then
      say "release $N_REV is marked as bad; release $U_REV stays"
      N_API="$U_API"; N_WEB="$U_WEB"; N_REV="$U_REV"
    fi
    [ "$N_API $N_WEB" != "$U_API $U_WEB" ] || FRESH=no
    [ "$N_ENV $N_YML" != "$U_ENV $U_YML" ] || CHANGED=no
  elif is_bad "$N_API" "$N_WEB"; then
    refuse "release $N_REV is marked as bad, and there is no other one"
  fi
  if [ "$FRESH $CHANGED" = "no no" ] && [ "$RAN" = yes ] && [ ! -e "$IN_PROGRESS" ]; then exit 0; fi
  if [ "$FRESH $CHANGED" != "no no" ] && is_not_applied "$N_API" "$N_WEB" "$N_ENV" "$N_YML"; then
    say "release $N_REV with this .env and compose.yml has failed before; correct them, or delete not-applied to try again"
    if [ "$IN_USE" = yes ] && { [ "$RAN" = no ] || [ -e "$IN_PROGRESS" ]; }; then start_in_use || exit 1; fi
    exit 1
  fi
  if [ "$FRESH" = yes ]; then
    { prove "$N_API" && prove "$N_WEB"; } || refuse "release $N_REV is not installed"
    if ! keep_by_digest; then say "pull of release $N_REV failed"; settle || exit 1; exit 0; fi
  fi
  write_candidate || refuse "the files in $ROOT cannot be written"
  log "installing release $N_REV (${N_API##*@} ${N_WEB##*@}), in use: ${U_REV:-none}"

  # 4. The database, still with the configuration in use.
  P_ENV="$N_ENV"; P_YML="$N_YML"; P_IMAGES="$CANDIDATE"
  if [ "$IN_USE" = yes ]; then P_ENV="$U_ENV"; P_YML="$U_YML"; P_IMAGES="$STATE"; fi
  up "$P_ENV" "$P_YML" "$P_IMAGES" postgres || refuse "the database does not start"

  # 5. Migrations, while the old containers keep running.
  if ! run_tool check; then
    grep -q 'pending migrations' <<< "$OUTPUT" || refuse "vocuc check failed: $(own_message)"
    dump_database || refuse "no migration without a good dump"
    if ! run_tool migrate; then
      log "the migration failed: $(own_message)"
      blame || log "the failure cannot be written down"
      if settle; then log "stopped; what was running still runs"; fi
      exit 1
    fi
    log "migrated for release $N_REV"
    delete_old_dumps || log "old dumps cannot be deleted"
  fi

  # 6. The containers.
  replace "$IN_PROGRESS" "$(now) $N_REV" || refuse "the files in $ROOT cannot be written"
  if ! start_candidate; then
    if [ "$IN_USE" = no ]; then
      log "release $N_REV is not healthy, and there is no earlier one to go back to: manual action needed (deploy/README.md)"
      exit 1
    fi
    blame || log "the failure cannot be written down"
    log "going back to release $U_REV with its configuration"
    start_in_use || exit 1
    exit 1
  fi

  # 7. Only now it is in use.
  promote || { log "the containers are healthy, but the files in $ROOT cannot be written: start again"; exit 1; }
  { rm -f "$NOT_APPLIED" && rm -f "$IN_PROGRESS"; } || { log "the files in $ROOT cannot be deleted: start again"; exit 1; }
  log "release $U_REV is in use"

  # 8. and 9. A failure here is no failure of the release.
  warm || log "warming the pages failed"
  clean_up || log "the clean up failed"
}

# ---- vocuc-deploy --rollback -------------------------------------------------------------------
rollback() {
  local rev api web yml live_env live_yml found=no
  { [ "$IN_USE" = yes ] && [ -s "$HISTORY" ]; } || die "there is no earlier release"
  while read -r _ rev api web yml; do
    if [ "$api $web" = "$U_API $U_WEB" ] || is_bad "$api" "$web"; then continue; fi
    found=yes; break
  done < <(tac "$HISTORY")
  [ $found = yes ] || die "there is no earlier release that is not marked as bad"
  [[ "$rev" =~ $REVISION && "$api" =~ $IMAGE && "$web" =~ $IMAGE && "$yml" =~ $CHECKSUM ]] || die "the history is damaged"
  [ "$(checksum "$SAVED/$yml.yml")" = "$yml" ] || die "the compose.yml of release $rev is not in saved/"
  { revision_of "$api" && revision_of "$web"; } > /dev/null || die "the images of release $rev are not on this machine"

  N_REV="$rev"; N_API="$api"; N_WEB="$web"; N_ENV="$U_ENV"; N_YML="$yml"
  log "going back from release $U_REV to release $N_REV"
  mark_bad "$U_REV" "$U_API" "$U_WEB" || die "bad-releases cannot be written"
  # Before state.env: otherwise the next start could put the live compose.yml under the old release.
  live_env="$(checksum "$ROOT/.env")"; live_yml="$(checksum "$ROOT/compose.yml")"
  if [ "$live_env $live_yml" != "$N_ENV $N_YML" ]; then
    mark_not_applied "$N_API" "$N_WEB" "${live_env:--}" "${live_yml:--}" || die "not-applied cannot be written"
  fi
  { write_candidate && replace "$IN_PROGRESS" "$(now) $N_REV"; } || die "the files in $ROOT cannot be written"
  if ! start_candidate; then
    mark_bad "$N_REV" "$N_API" "$N_WEB" || log "bad-releases cannot be written"
    log "release $N_REV is not healthy; going back to release $U_REV"
    start_in_use || exit 1
    exit 1
  fi
  { promote && rm -f "$IN_PROGRESS"; } || { log "the containers are healthy, but the files in $ROOT cannot be written: start again"; exit 1; }
  log "release $U_REV is in use"
}

# ---- start -------------------------------------------------------------------------------------
[ -f "$ROOT/agent.conf" ] || die "not installed: run deploy/agent/install.sh"
STEP_TIMEOUT="$(conf STEP_TIMEOUT 1800)"; WAIT_TIMEOUT="$(conf WAIT_TIMEOUT 180)"; KEEP_DUMPS="$(conf KEEP_DUMPS 5)"
for name in STEP_TIMEOUT WAIT_TIMEOUT KEEP_DUMPS; do
  [[ "${!name}" =~ ^[1-9][0-9]{0,6}$ ]] || die "$name in agent.conf must be a number above 0"
done
IMAGE_API="$(conf IMAGE_api "")"; IMAGE_WEB="$(conf IMAGE_web "")"
for name in IMAGE_API IMAGE_WEB; do
  [[ "${!name}" =~ ^[a-z0-9][a-z0-9._:/-]*/[a-z0-9._-]+:[A-Za-z0-9_][A-Za-z0-9._-]*$ ]] \
    || die "agent.conf must name IMAGE_api and IMAGE_web, each with a tag (deploy/agent/agent.conf.example)"
done

case "$(engine info --format '{{.SecurityOptions}}' 2> /dev/null)" in
  *name=rootless*) ;;
  *) die "the rootless Docker engine is not available" ;;
esac
if [ $MODE = deploy ]; then
  { [ -f "$ROOT/.env" ] && [ ! -L "$ROOT/.env" ] && [ "$(stat -c %a "$ROOT/.env")" = 600 ]; } \
    || die "$ROOT/.env must be a file with mode 600 (deploy/README.md)"
fi

# Every program that this script starts holds the lock too. So if only the script was killed, the next
# start waits until its last step has ended.
exec 9> "$ROOT/.lock"
if ! flock -w 3 9; then
  [ $MODE = deploy ] || die "a deploy is running; nothing was changed"
  say "another deploy is running"
  exit 0
fi

cd "$ROOT"
mkdir -p "$SAVED"
chmod 700 "$SAVED"
trap report EXIT
load_state
if all_running; then RAN=yes; else RAN=no; fi
"$MODE"
