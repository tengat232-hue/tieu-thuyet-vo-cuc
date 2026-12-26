#!/usr/bin/env bash
# OP-01, part 1: the database has a network of its own. The real compose file, on an engine without root as in
# production, first as an update of the old file (before-op-01/), then the way back, then forward again.
# The api and web images are the stand-ins of M0-22. It changes the machine, so it refuses to run anywhere else.
# PROTECTED (ADR-048): a module branch must not change it.
# shellcheck disable=SC2015,SC2016,SC2088  # `fail` ends the script; quoted scripts expand later, in the other user's shell
set -euo pipefail
if [ "${GITHUB_ACTIONS:-}" != true ] || [ "${RUNNER_ENVIRONMENT:-}" != github-hosted ]; then
  echo "only on a GitHub-hosted machine, never on a server" >&2; exit 1
fi
cd "$(dirname "$0")/../.."
U=vocucnet; name=start

fail() { echo "FAIL $name: $*" >&2; exit 1; }
ok() { echo "ok   $name (${SECONDS} s)"; }
as() { sudo -u "$U" env -i HOME="/home/$U" USER="$U" PATH=/usr/bin:/bin:/usr/sbin:/sbin XDG_RUNTIME_DIR="/run/user/$ID" \
  DBUS_SESSION_BUS_ADDRESS="unix:path=/run/user/$ID/bus" DOCKER_HOST="unix:///run/user/$ID/docker.sock" bash -euo pipefail -c "cd; $1"; }
finish() {
  local code=$?
  if [ "$code" != 0 ] && [ -n "${ID:-}" ]; then { as 'docker ps -a; docker network ls; tail -n 20 compose.log' || true; } >&2; fi
  if [ -n "${ID:-}" ]; then as 'docker ps -aq | xargs -r docker rm -f > /dev/null; systemctl --user stop docker' > /dev/null 2>&1 || true; sudo pkill -u "$U" serve.pl || true; fi
  exit "$code"
}
trap finish EXIT

name=engine_without_root
# The images are built on the engine of the machine meanwhile, and handed over.
postgres="$(sed -n 's/^FROM \(postgres:[^ ]*\) AS base$/\1/p' scripts/tests/stand-in/Dockerfile)"
{ for t in api web; do docker build -q --target $t --build-arg REVISION=v1 -t stand-in-$t scripts/tests/stand-in; done
  docker pull -q "$postgres"; docker tag "$postgres" stand-in-postgres; } > "$RUNNER_TEMP/build.log" 2>&1 & build=$!
export NEEDRESTART_SUSPEND=1
sudo apt-get update -qq; sudo -E apt-get install -y -qq uidmap slirp4netns dbus-user-session > /dev/null
if ! command -v dockerd-rootless-setuptool.sh > /dev/null; then
  sudo install -d -m 755 /etc/apt/keyrings
  sudo curl -fsSL https://download.docker.com/linux/ubuntu/gpg -o /etc/apt/keyrings/docker.asc
  echo "deb [arch=$(dpkg --print-architecture) signed-by=/etc/apt/keyrings/docker.asc] https://download.docker.com/linux/ubuntu $(sed -n 's/^VERSION_CODENAME=//p' /etc/os-release) stable" \
    | sudo tee /etc/apt/sources.list.d/docker-ci.list > /dev/null
  sudo apt-get update -qq; sudo -E apt-get install -y -qq docker-ce-rootless-extras > /dev/null
fi
sudo sysctl -qw kernel.apparmor_restrict_unprivileged_userns=0
sudo sed -i '/^XDG_/d' /etc/environment
sudo useradd -m -s /bin/bash "$U"; ID="$(id -u "$U")"
sudo setfacl -R -b -k "/home/$U"
sudo install -D -m 644 deploy/agent/user-delegate.conf "/etc/systemd/system/user@$ID.service.d/50-vocuc.conf"
sudo systemctl daemon-reload; sudo loginctl enable-linger "$U"
for _ in $(seq 60); do [ -S "/run/user/$ID/bus" ] && break; sleep 0.5; done
as 'dockerd-rootless-setuptool.sh install --force > setup.log 2>&1 || { cat setup.log; exit 1; }'
tar c deploy scripts/tests/stand-in scripts/tests/before-op-01 | sudo -u "$U" tar x -C "/home/$U"
wait "$build" || { cat "$RUNNER_TEMP/build.log" >&2; fail "the stand-in images"; }
docker save stand-in-api stand-in-web stand-in-postgres | as 'docker load -q > /dev/null'
as 'umask 077
    for v in VOCUC_PG_SUPERUSER_PASSWORD VOCUC_MIGRATOR_PASSWORD VOCUC_APP_PASSWORD VOCUC_READONLY_PASSWORD VOCUC_REVALIDATE_SECRET; do
      echo "$v=$(openssl rand -hex 32)"; done > env
    printf "VOCUC_API_IMAGE=stand-in-api\nVOCUC_WEB_IMAGE=stand-in-web\nVOCUC_POSTGRES_IMAGE=stand-in-postgres\nVOCUC_PUBLIC_ORIGIN=https://site.example\nVOCUC_HOST_IP=%s\nVOCUC_PG_OOM_SCORE_ADJ=0\n" "$(hostname -I | cut -d" " -f1)" >> env'
# Only two waiting times differ from the real file: the health checks run more often, and the stand-ins are stopped sooner.
as 'printf "services:\n  postgres: { healthcheck: { interval: 1s, retries: 60 } }\n" > quick.yml; for s in api worker web; do printf "  %s: { healthcheck: { interval: 1s, retries: 60 }, stop_grace_period: 1s }\n" $s >> quick.yml; done'
# What the worker asks for on the host itself: the local nginx (VOCUC_WARM_BASE_URL, port 8008).
as 'REVISION=nginx BROKEN= setsid perl scripts/tests/stand-in/serve.pl 8008 > /dev/null 2>&1 < /dev/null &'
ok

# ---- helpers ------------------------------------------------------------------------------------
compose() { as "docker compose --project-name vocuc --project-directory $1 --profile tools -f $1/compose.yml -f quick.yml --env-file env $2"; }
answer() { curl -fsS --max-time 5 "http://127.0.0.1:$1/" 2> /dev/null || true; }
start() {  # start FOLDER: as the deploy agent does it
  compose "$1" "up -d --remove-orphans api worker web >> compose.log 2>&1" || fail "docker compose up with $1/compose.yml: $(as 'tail -n 3 compose.log' | tr '\n' ' ')"
  for _ in $(seq 60); do [ "$(answer 3000 | cut -d' ' -f1) $(answer 8080 | cut -d' ' -f1)" = "v1 v1" ] && return; sleep 0.5; done
  fail "the site does not answer with $1/compose.yml"
}
inside() { as "docker exec vocuc-$1-1 $2"; }                 # inside SERVICE COMMAND
reaches() { inside "$1" "timeout 2 bash -c 'exec 3<> /dev/tcp/$2/$3' 2> /dev/null"; }   # reaches FROM HOST PORT
addresses() { as "docker inspect -f '{{range .NetworkSettings.Networks}}{{.IPAddress}} {{end}}' vocuc-$1-1"; }
gateways() { as 'docker network ls -q --filter label=com.docker.compose.project=vocuc | xargs docker network inspect -f "{{range .IPAM.Config}}{{.Gateway}} {{end}}"'; }
# Without what listens only inside the container, such as Docker's own name server at 127.0.0.11.
listening() { inside "$1" "cat /proc/net/tcp /proc/net/tcp6" | awk '$4 == "0A" {split($2, a, ":"); if (a[1] !~ /7F$|^0+1000000$/) print a[2]}' | sort -u | while read -r port; do echo $((16#$port)); done; }
sql() { as "docker exec vocuc-postgres-1 psql -U postgres -d vocuc -qAtc \"$1\""; }
containers() { as 'docker ps -q --no-trunc --filter label=com.docker.compose.project=vocuc | sort'; }

separated() {  # the whole rule; run after each step forward
  local host port
  for host in postgres vocuc-postgres-1 "$(as "docker inspect -f '{{.Config.Hostname}}' vocuc-postgres-1")"; do
    if inside web "getent hosts $host" > /dev/null; then fail "web knows the name $host"; fi
  done
  # shellcheck disable=SC2046
  for host in postgres $(addresses postgres) $(gateways); do
    for port in 5432 $(listening postgres); do
      if reaches web "$host" "$port"; then fail "web reaches the database at $host:$port"; fi
    done
  done
  for service in api worker; do
    reaches "$service" postgres 5432 || fail "$service does not reach the database"
  done
  inside worker "vocuc check" > /dev/null || fail "the worker cannot use the database"
}

# ---- before: the probe sees what is open -----------------------------------------------------------
name=probe_sees_the_old_hole
compose scripts/tests/before-op-01 "run --rm migrate >> compose.log 2>&1" || fail "migrate"
start scripts/tests/before-op-01
reaches web postgres 5432 && reaches web "$(addresses postgres | cut -d' ' -f1)" 5432 || fail "with the old file web reaches the database; the probe does not see it"
[ "$(listening postgres)" = 5432 ] || fail "the database listens at: $(listening postgres)"
sql "insert into demo.v1 values (42)"; ok

# ---- the update --------------------------------------------------------------------------------------
name=update_of_a_running_site
start deploy
[ "$(sql "select id from demo.v1")" = 42 ] || fail "the data is gone"
before="$(containers)"; start deploy; [ "$(containers)" = "$before" ] || fail "a second start replaced a container"
compose deploy "run --rm migrate >> compose.log 2>&1" || fail "migrate does not work"; ok

name=web_does_not_reach_the_database
separated
if as "docker inspect -f '{{json .Config.Env}}' vocuc-web-1" | grep -qF "$(sudo cat "/home/$U/env" | sed -n 's/^VOCUC_.*PASSWORD=//p')"; then fail "web knows a password of the database"; fi; ok

name=database_reaches_nothing_outside
outside="$(getent ahostsv4 github.com | awk 'NR == 1 {print $1}')"; host="$(hostname -I | cut -d' ' -f1)"
reaches worker "$outside" 443 && reaches worker "$host" 8008 || fail "the worker reaches nothing outside: the probe is no proof"
# shellcheck disable=SC2046
for target in "$outside 443" "github.com 443" "$host 8008" "host.docker.internal 8008" "web 3000" $(printf '%s:3000 ' $(addresses web)); do
  read -r to port <<< "${target/:/ }"
  if reaches postgres "$to" "$port"; then fail "the database reaches $to:$port"; fi
done; ok

name=the_site_works_as_before
refresh="$(inside worker 'printenv VOCUC_REVALIDATE_URL')"; warm="$(inside worker 'printenv VOCUC_WARM_BASE_URL')"
for url in "$refresh" "$warm"; do
  [[ "$url" =~ ^http://([^:/]+):([0-9]+) ]] || fail "address $url"
  reaches worker "${BASH_REMATCH[1]}" "${BASH_REMATCH[2]}" || fail "the worker does not reach $url: no page is refreshed"
done
[[ "$(inside web 'printenv VOCUC_INTERNAL_API_URL')" =~ ^http://([^:/]+):([0-9]+) ]] && reaches web "${BASH_REMATCH[1]}" "${BASH_REMATCH[2]}" || fail "web does not reach the api"
trusted="$(inside api 'printenv VOCUC_TRUSTED_PROXY')"
[ "$(answer 8080)" = "v1 $trusted" ] || fail "the api trusts $trusted, but sees: $(answer 8080)"
open="$(sudo ss -ltnH | awk '{print $4}' | grep -E ':(3000|8080|5432)$' | sort)"
[ "$open" = "$(printf '127.0.0.1:3000\n127.0.0.1:8080')" ] || fail "ports on the host: $open"; ok

# ---- the way back, and forward again ----------------------------------------------------------------
name=the_way_back
start scripts/tests/before-op-01
[ "$(sql "select id from demo.v1")" = 42 ] || fail "the data is gone"
reaches web postgres 5432 || fail "that is not the old file"; ok

name=forward_again
start deploy; separated; ok
echo "network ok"
