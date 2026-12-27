#!/usr/bin/env bash
# OP-04: the covers. The real compose file and the real api image, on an engine without root as in production:
# an update from the file of before (before-op-04/), also with an image that does not have the folder yet, an update
# of the image, the way back, and forward again. What was written stays, and the program may write.
# web is the stand-in of M0-22. It changes the machine, so it refuses to run anywhere else.
# PROTECTED (ADR-048): a module branch must not change it.
# shellcheck disable=SC2015,SC2016  # `fail` ends the script; quoted scripts expand later, in the other user's shell
set -euo pipefail
if [ "${GITHUB_ACTIONS:-}" != true ] || [ "${RUNNER_ENVIRONMENT:-}" != github-hosted ]; then
  echo "only on a GitHub-hosted machine, never on a server" >&2; exit 1
fi
cd "$(dirname "$0")/../.."
U=vocucmedia; name=start; DIR=/var/lib/vocuc/media; OWNER=65532

fail() { echo "FAIL $name: $*" >&2; exit 1; }
ok() { echo "ok   $name (${SECONDS} s)"; }
as() { sudo -u "$U" env -i HOME="/home/$U" USER="$U" PATH=/usr/bin:/bin:/usr/sbin:/sbin XDG_RUNTIME_DIR="/run/user/$ID" \
  DBUS_SESSION_BUS_ADDRESS="unix:path=/run/user/$ID/bus" DOCKER_HOST="unix:///run/user/$ID/docker.sock" bash -euo pipefail -c "cd; $1"; }
finish() {
  local code=$?
  if [ "$code" != 0 ] && [ -n "${ID:-}" ]; then { as 'docker ps -a; docker volume ls; tail -n 20 compose.log; docker logs --tail 20 vocuc-api-1' || true; } >&2; fi
  if [ -n "${ID:-}" ]; then as 'docker ps -aq | xargs -r docker rm -f > /dev/null; systemctl --user stop docker' > /dev/null 2>&1 || true; fi
  exit "$code"
}
trap finish EXIT
others() { docker ps -q --no-trunc | sort; }   # what runs on the engine of the machine and is none of our business
OTHERS="$(others)"

name=images_and_engine_without_root
images() {
  docker build -q -t media-api:new backend
  # The release before: the same program, but the image has no folder.
  local base; base="$(sed -nE 's/^FROM ([^ ]+).*/\1/p' backend/Dockerfile | tail -n 1)"
  printf 'FROM media-api:new AS new\nFROM %s\nCOPY --from=new /usr/local/bin/vocuc /usr/local/bin/vocuc\nUSER nonroot\nENTRYPOINT ["vocuc"]\n' "$base" | docker build -q -t media-api:old -
  printf 'FROM media-api:new\nLABEL next=release\n' | docker build -q -t media-api:next -
  docker build -q --target web --build-arg REVISION=v1 -t stand-in-web scripts/tests/stand-in
  docker build -q --target base --build-arg REVISION=v1 -t stand-in-postgres scripts/tests/stand-in
}
images > "$RUNNER_TEMP/build.log" 2>&1 & build=$!
export NEEDRESTART_SUSPEND=1
sudo apt-get update -qq; sudo -E apt-get install -y -qq uidmap slirp4netns dbus-user-session > /dev/null
if ! command -v dockerd-rootless-setuptool.sh > /dev/null; then
  sudo install -d -m 755 /etc/apt/keyrings
  sudo curl -fsSL https://download.docker.com/linux/ubuntu/gpg -o /etc/apt/keyrings/docker.asc
  echo "deb [arch=$(dpkg --print-architecture) signed-by=/etc/apt/keyrings/docker.asc] https://download.docker.com/linux/ubuntu $(sed -n 's/^VERSION_CODENAME=//p' /etc/os-release) stable" \
    | sudo tee /etc/apt/sources.list.d/docker-ci.list > /dev/null
  # This also updates the engine of the machine. It must not restart: everything that runs there would stop, the build
  # above and the database of the tests that come after this one. Programs started later are the new ones.
  [ ! -e /usr/sbin/policy-rc.d ] || fail "this machine has a policy-rc.d of its own"
  printf '#!/bin/sh\nexit 101\n' | sudo install -m 755 /dev/stdin /usr/sbin/policy-rc.d
  sudo apt-get update -qq; sudo -E apt-get install -y -qq docker-ce-rootless-extras > /dev/null || installed=no
  sudo rm /usr/sbin/policy-rc.d; [ "${installed:-yes}" = yes ] || fail "docker-ce-rootless-extras"
fi
sudo sysctl -qw kernel.apparmor_restrict_unprivileged_userns=0
sudo sed -i '/^XDG_/d' /etc/environment
sudo useradd -m -s /bin/bash "$U"; ID="$(id -u "$U")"
sudo setfacl -R -b -k "/home/$U"
sudo install -D -m 644 deploy/agent/user-delegate.conf "/etc/systemd/system/user@$ID.service.d/50-vocuc.conf"
sudo systemctl daemon-reload; sudo loginctl enable-linger "$U"
for _ in $(seq 60); do [ -S "/run/user/$ID/bus" ] && break; sleep 0.5; done
as 'dockerd-rootless-setuptool.sh install --force > setup.log 2>&1 || { cat setup.log; exit 1; }'
as 'docker info --format "engine {{.ServerVersion}}, images: {{.Driver}}, {{.SecurityOptions}}"'
tar c deploy scripts/tests/before-op-04 | sudo -u "$U" tar x -C "/home/$U"
wait "$build" || { tail -n 40 "$RUNNER_TEMP/build.log" >&2; fail "the images"; }
docker save media-api:old media-api:new media-api:next stand-in-web stand-in-postgres | as 'docker load -q > /dev/null'
as 'umask 077
    for v in VOCUC_PG_SUPERUSER_PASSWORD VOCUC_MIGRATOR_PASSWORD VOCUC_APP_PASSWORD VOCUC_READONLY_PASSWORD VOCUC_REVALIDATE_SECRET; do
      echo "$v=$(openssl rand -hex 32)"; done > env
    printf "VOCUC_WEB_IMAGE=stand-in-web\nVOCUC_POSTGRES_IMAGE=stand-in-postgres\nVOCUC_PUBLIC_ORIGIN=https://site.example\nVOCUC_HOST_IP=%s\nVOCUC_PG_OOM_SCORE_ADJ=0\n" "$(hostname -I | cut -d" " -f1)" >> env
    for i in old new next; do echo "VOCUC_API_IMAGE=media-api:$i" > "image-$i"; done
    printf "services:\n  postgres: { healthcheck: { interval: 1s, retries: 60 } }\n" > quick.yml
    for s in api worker web; do printf "  %s: { healthcheck: { interval: 1s, retries: 60 }, stop_grace_period: 1s }\n" $s >> quick.yml; done'
ok

# ---- helpers ------------------------------------------------------------------------------------
BEFORE=scripts/tests/before-op-04/compose.yml; NOW=deploy/compose.yml
compose() {  # compose FILE IMAGE ARGUMENTS
  as "docker compose --project-name vocuc --project-directory deploy --profile tools -f $1 -f quick.yml --env-file env --env-file image-$2 $3 >> compose.log 2>&1"
}
start() {  # start FILE IMAGE: as the deploy agent does it
  compose "$1" "$2" "up -d --wait --wait-timeout 120 api worker web" || fail "$1 with the $2 image is not healthy: $(as 'tail -n 3 compose.log' | tr '\n' ' ')"
}
containers() { as 'docker ps -q --no-trunc --filter label=com.docker.compose.project=vocuc | sort'; }
volumes() { as "docker inspect -f '{{range .Mounts}}{{if ne .Type \"tmpfs\"}}{{.Type}} {{.Name}} {{.Destination}} {{.RW}},{{end}}{{end}}' $1"; }
# What a container sees and may do, as its own user: neither image has a shell, so another container borrows its volumes.
like() { as "docker run --rm --network none --cap-drop ALL --user $OWNER:$OWNER --volumes-from $1 --entrypoint sh stand-in-postgres -c '$2'"; }
write() { like "vocuc-$1-1" "umask 077; mkdir -p $DIR/orig/$2 && head -c 300000 /dev/urandom > $DIR/orig/$2/cover && sha256sum < $DIR/orig/$2/cover"; }
sum() { like "vocuc-$1-1" "sha256sum < $DIR/orig/$2/cover"; }
stored() { as "docker run --rm --network none -v vocuc_media:/v:ro --entrypoint sh stand-in-postgres -c 'sha256sum < /v/orig/$1/cover'"; }
has_volume() { as 'docker volume ls -q' | grep -qx vocuc_media; }
one_volume() {  # the volume is at the api and the worker, and nowhere else
  local s
  for s in api worker; do
    [ "$(volumes "vocuc-$s-1")" = "volume vocuc_media $DIR true," ] || fail "$s has: $(volumes "vocuc-$s-1")"
    [ "$(as "docker inspect -f '{{.HostConfig.ReadonlyRootfs}}' vocuc-$s-1")" = true ] || fail "$s can write outside the volume"
  done
  for s in web postgres; do if grep -q media <<< "$(volumes "vocuc-$s-1")"; then fail "$s has: $(volumes "vocuc-$s-1")"; fi; done
}

name=the_site_before
compose $BEFORE old "run --rm migrate" || fail "migrate: $(as 'tail -n 3 compose.log')"
start $BEFORE old
if has_volume; then fail "the volume is there already: the test proves nothing"; fi; ok

name=new_file_with_the_image_before
start $NOW old
has_volume || fail "no volume vocuc_media, but: $(as 'docker volume ls -q' | paste -sd' ')"
one_volume
[ "$(like vocuc-api-1 "stat -c %u $DIR")" = 0 ] || fail "the volume does not belong to root: the next step proves nothing"; ok

name=the_program_may_write
start $NOW new; one_volume
owner="$(like vocuc-api-1 "stat -c %u $DIR")"; [ "$owner" = $OWNER ] || fail "the folder belongs to $owner, not to $OWNER"
api="$(write api a)" || fail "the api cannot write"
worker="$(write worker b)" || fail "the worker cannot write"
[ "$(sum worker a)" = "$api" ] && [ "$(sum api b)" = "$worker" ] || fail "api and worker do not see the same files"
same() { [ "$(sum api a) $(sum worker b)" = "$api $worker" ] || fail "a file is gone or changed"; }
before="$(containers)"; start $NOW new; [ "$(containers)" = "$before" ] || fail "a second start replaced a container"; ok

name=migrate_has_no_volume
compose $NOW new "run -d --no-deps --name media-migrate migrate check" || fail "migrate: $(as 'tail -n 3 compose.log')"
[ -z "$(volumes media-migrate)" ] || fail "migrate has: $(volumes media-migrate)"
as 'docker rm -f media-migrate > /dev/null'; ok

name=an_update_of_the_image
before="$(containers)"; start $NOW next; same
[ "$(containers)" != "$before" ] || fail "nothing was replaced: the test proves nothing"; ok

name=the_way_back
start $BEFORE old
[ -z "$(volumes vocuc-api-1)" ] || fail "that is not the old file"
[ "$(stored a) $(stored b)" = "$api $worker" ] || fail "a file is gone or changed"; ok

name=forward_again
start $NOW next; one_volume; same
write api c > /dev/null || fail "the api cannot write any more"; ok

name=a_new_site
compose $NOW new "down -v" || fail "down"
compose $NOW new "run --rm migrate" || fail "migrate"
start $NOW new; one_volume
write api a > /dev/null && write worker b > /dev/null || fail "a new volume belongs to: $(like vocuc-api-1 "stat -c %u:%a $DIR")"
[ "$(like vocuc-api-1 "stat -c %u $DIR")" = $OWNER ] || fail "the folder does not belong to $OWNER"; ok

name=nothing_else_was_stopped
[ "$(others)" = "$OTHERS" ] || fail "containers of others were stopped or started: $(docker ps -a | tail -n +2)"; ok
echo "media ok"
