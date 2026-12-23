#!/usr/bin/env bash
# M0-22: tests the production deploy path for real, on a throwaway GitHub machine: a user without sudo
# and without the docker group installs the agent on a rootless engine, deploys the whole stack with a
# real PostgreSQL, migrates, survives broken releases and an engine restart, and goes back.
# The api and web images are small stand-ins (stand-in/), not signed by release.yml, so cosign is a stand-in too. It changes the machine, so it refuses to run anywhere else.
# shellcheck disable=SC1091,SC2016,SC2088  # quoted scripts expand later, in the deploy user's shell
set -euo pipefail
if [ "${GITHUB_ACTIONS:-}" != true ] || [ "${RUNNER_ENVIRONMENT:-}" != github-hosted ]; then
  echo "only on a GitHub-hosted machine, never on a server" >&2; exit 1
fi
cd "$(dirname "$0")/../.."
U=vocucdeploy; REG=127.0.0.1:5000

step() { echo; echo "== $*"; }
fail() { echo "FAIL: $*" >&2; exit 1; }
diagnose() {  # on any failure: versions and the logs of the deploy user's services
  local code=$?; [ "$code" -ne 0 ] || return 0
  { echo "== diagnosis (exit $code)"; docker --version; rootlesskit --version; uname -r
    sudo journalctl _UID="${ID:-0}" -n 300 --no-pager -o cat | grep -v level=info | tail -n 60
    sudo ls -la "/home/$U/vocuc/prod"
    as '~/vocuc/bin/vdocker ps -a'
    sudo tail -n 40 "/home/$U/vocuc/prod/deploy.log"; } >&2 || true
}
trap diagnose EXIT
as() {  # run a script as the deploy user, with that user's systemd session
  sudo -u "$U" env -i HOME="/home/$U" USER="$U" PATH=/usr/bin:/bin:/usr/sbin:/sbin REG="$REG" \
    XDG_RUNTIME_DIR="/run/user/$ID" DBUS_SESSION_BUS_ADDRESS="unix:path=/run/user/$ID/bus" \
    bash -euo pipefail -c "cd; $1"
}
answer() { curl -fsS --max-time 5 "http://127.0.0.1:$1/" || true; }   # "<revision> <client address>"
serves() { [ "$(answer 3000 | cut -d' ' -f1)" = "$1" ] && [ "$(answer 8080 | cut -d' ' -f1)" = "$1" ]; }
wait_serves() { for _ in $(seq 60); do serves "$1" && return; sleep 1; done; fail "the site does not serve $1"; }

step "root part (deploy/agent/README.md, step 1)"
sudo apt-get update -qq
sudo apt-get install -y -qq uidmap slirp4netns dbus-user-session > /dev/null
if ! command -v dockerd-rootless-setuptool.sh > /dev/null; then
  sudo install -d -m 755 /etc/apt/keyrings
  sudo curl -fsSL https://download.docker.com/linux/ubuntu/gpg -o /etc/apt/keyrings/docker.asc
  echo "deb [arch=$(dpkg --print-architecture) signed-by=/etc/apt/keyrings/docker.asc] https://download.docker.com/linux/ubuntu $(. /etc/os-release; echo "$VERSION_CODENAME") stable" \
    | sudo tee /etc/apt/sources.list.d/docker-ci.list > /dev/null
  sudo apt-get update -qq
  sudo apt-get install -y -qq docker-ce-rootless-extras > /dev/null
fi
# Ubuntu only: allow user namespaces for programs without an AppArmor profile (Oracle Linux has no such rule).
sudo sysctl -qw kernel.apparmor_restrict_unprivileged_userns=0
# GitHub's image points every user at the runner account's XDG folders; a normal server does not.
sudo sed -i '/^XDG_/d' /etc/environment
sudo useradd -m -s /bin/bash "$U"; ID="$(id -u "$U")"
# GitHub's /home has default ACLs, which overrule the umask and break volumes in a user namespace. Ours has none.
sudo setfacl -R -b -k "/home/$U"
sudo install -D -m 644 deploy/agent/user-delegate.conf "/etc/systemd/system/user@$ID.service.d/50-vocuc.conf"
sudo systemctl daemon-reload
sudo loginctl enable-linger "$U"
for _ in $(seq 30); do [ -S "/run/user/$ID/bus" ] && break; sleep 1; done
sudo install -d -o "$U" -g "$U" "/home/$U/repo"
git archive HEAD deploy scripts/tests/stand-in | sudo -u "$U" tar x -C "/home/$U/repo"

step "the deploy user has no way to root"
if as 'sudo -n true' 2> /dev/null; then fail "the deploy user has sudo"; fi
if as 'docker -H unix:///var/run/docker.sock ps' > /dev/null 2>&1; then fail "the deploy user can use the root engine"; fi

step "user part (step 2)"
as 'mkdir -p -m 700 ~/vocuc/docker-cli
    DOCKER_CONFIG=~/vocuc/docker-cli dockerd-rootless-setuptool.sh install --force > setup.log 2>&1 || { cat setup.log; exit 1; }
    mkdir -p ~/.config/docker; echo "{\"features\": {\"containerd-snapshotter\": true}}" > ~/.config/docker/daemon.json
    systemctl --user restart docker; sleep 3
    DOCKER_HOST=unix:///run/user/$(id -u)/docker.sock docker info --format "store: {{.Driver}} {{.DriverStatus}}"
    repo/deploy/agent/install.sh'
# A registry inside the rootless engine stands in for GHCR.
as '~/vocuc/bin/vdocker run -d --name registry --restart unless-stopped -p 127.0.0.1:5000:5000 registry:2 > /dev/null
    cd ~/vocuc/prod
    sed -i "s#^IMAGE_api=.*#IMAGE_api=$REG/vocuc-api:main#; s#^IMAGE_web=.*#IMAGE_web=$REG/vocuc-web:main#; s/^WAIT_TIMEOUT=.*/WAIT_TIMEOUT=90/" agent.conf
    umask 077
    for v in VOCUC_PG_SUPERUSER_PASSWORD VOCUC_MIGRATOR_PASSWORD VOCUC_APP_PASSWORD VOCUC_READONLY_PASSWORD VOCUC_REVALIDATE_SECRET; do
      echo "$v=$(openssl rand -hex 32)"; done > .env
    printf "VOCUC_PUBLIC_ORIGIN=https://site.example\nVOCUC_HOST_IP=%s\nVOCUC_PG_OOM_SCORE_ADJ=0\n" "$(hostname -I | cut -d" " -f1)" >> .env
    chmod 600 .env'
C='~/vocuc/bin/vdocker compose -f ~/vocuc/prod/compose.yml --env-file ~/vocuc/prod/.env --env-file ~/vocuc/prod/state.env'
release() {  # release <revision> <migrations> [broken: migrate, 8080 or 3000]
  as "cd repo/scripts/tests/stand-in; for t in api web; do
        ~/vocuc/bin/vdocker build -q --target \$t --build-arg REVISION=$1 --build-arg MIGRATIONS=$2 --build-arg BROKEN=${3:-} -t \$REG/vocuc-\$t:main . > /dev/null
        ~/vocuc/bin/vdocker push -q \$REG/vocuc-\$t:main > /dev/null; done"
}
deploy() { as 'systemctl --user start vocuc-deploy.service' || fail "the deploy service failed"; }
refused() { if as 'systemctl --user start vocuc-deploy.service' 2> /dev/null; then fail "the failed deploy looks successful"; fi; }
tables() { as "$C exec -T postgres psql -U postgres -d vocuc -Atc \"select count(*) from pg_tables where schemaname = 'demo'\" < /dev/null"; }
dumps() { as 'ls ~/vocuc/prod/dumps | wc -l'; }
containers() { as '~/vocuc/bin/vdocker ps -q --no-trunc --filter label=com.docker.compose.project=vocuc | sort'; }

step "without cosign nothing starts"
release v1 1; refused
[ -z "$(containers)" ] || fail "a container was started without a proof of origin"
as 'cat > ~/vocuc/bin/cosign; chmod 700 ~/vocuc/bin/cosign' <<'S'
#!/usr/bin/env bash
case "$1 $*" in version*json*) echo '{"gitVersion": "v3.1.7"}' ;; version*) echo "GitVersion:    v3.1.7" ;;
  verify-attestation*" 127.0.0.1:5000/vocuc-"*@sha256:*) echo '{}' ;; *) echo "Error: no matching attestations" >&2; exit 1 ;; esac
S

step "first deploy, with migrations"
deploy; wait_serves v1
[ "$(tables) $(dumps)" = "1 1" ] || fail "tables and dumps: $(tables) $(dumps)"

step "not root on the host, and every limit of compose.yml is active"
total=0
for want in "postgres 70000 3221225472" "api 70000 536870912" "worker 30000 402653184" "web 100000 1610612736"; do
  read -r svc cpu memory <<< "$want"
  cid="$(as "~/vocuc/bin/vdocker ps -q --filter label=com.docker.compose.project=vocuc --filter label=com.docker.compose.service=$svc")"
  pid="$(as "~/vocuc/bin/vdocker inspect -f '{{.State.Pid}}' $cid")"
  uid="$(stat -c %u "/proc/$pid")"; cg="/sys/fs/cgroup$(cut -d: -f3 "/proc/$pid/cgroup")"
  echo "$svc: host uid $uid, cpu.max=$(cat "$cg/cpu.max") memory.max=$(cat "$cg/memory.max") pids.max=$(cat "$cg/pids.max")"
  [ "$uid" -ge 100000 ] || fail "$svc runs as host uid $uid"
  [ "$(cat "$cg/cpu.max") $(cat "$cg/memory.max")" = "$cpu 100000 $memory" ] || fail "$svc has wrong limits"
  [ "$(cat "$cg/pids.max")" != max ] || fail "$svc has no process limit"
  total=$((total + memory))
done
[ "$total" = 5771362304 ] || fail "total memory $total"
listening="$(ss -ltnH | awk '{print $4}')"
for port in 3000 8080; do grep -qx "127.0.0.1:$port" <<< "$listening" || fail "port $port is not bound to 127.0.0.1 only"; done
if grep -qE ':5432$' <<< "$listening"; then fail "PostgreSQL is reachable from the host"; fi

step "the api sees the host as the gateway, the address it trusts"
[ "$(answer 8080)" = "v1 172.30.0.1" ] || fail "the api sees: $(answer 8080)"

step "the same release again restarts nothing"
before="$(containers)"; deploy; [ "$(containers)" = "$before" ] || fail "a container was replaced"

step "update with a migration"
release v2 2; deploy; wait_serves v2
[ "$(tables) $(dumps)" = "2 2" ] || fail "tables and dumps: $(tables) $(dumps)"
GOOD="$(as 'cat ~/vocuc/prod/state.env')"
good() { wait_serves v2; [ "$(as 'cat ~/vocuc/prod/state.env')" = "$GOOD" ] || fail "state.env does not name the good release"; }

step "a broken .env goes back, and only the correction is needed"
before="$(containers)"; as 'cp -p ~/vocuc/prod/.env ~/good.env'
broken() { as "cat ~/good.env > ~/vocuc/prod/.env; $1 ~/vocuc/prod/.env"; refused; good; }
broken 'sed -i "s/^VOCUC_APP_PASSWORD=.*/VOCUC_APP_PASSWORD=not-the-one-in-the-database/"'
broken 'sed -i "s/^VOCUC_APP_PASSWORD=/VOCUC APP_PASSWORD=/"'   # Compose cannot read it, and quotes the line
[ "$(containers)" = "$before" ] || fail "a container was replaced"
broken 'echo API_PORT=3000 >>'   # the port of web: the api cannot start
as 'cat ~/good.env > ~/vocuc/prod/.env; echo "# a comment" >> ~/vocuc/prod/compose.yml'
before="$(containers)"; deploy; wait_serves v2
[ "$(containers)" = "$before" ] || fail "the saved compose.yml does not mean the same as the live one"
[ "$(as 'stat -c %a ~/vocuc/prod/saved/*.env')" = 600 ] || fail "not one private copy of .env: $(as 'ls -l ~/vocuc/prod/saved')"
GOOD="$(as 'cat ~/vocuc/prod/state.env')"

step "the dump can be restored"
as "$C exec -T postgres createdb -U postgres restored < /dev/null
    cat \"\$(ls -1 ~/vocuc/prod/dumps/*.dump | tail -1)\" | $C exec -T postgres pg_restore -U postgres -d restored --exit-on-error"
[ "$(as "$C exec -T postgres psql -U postgres -d restored -Atc \"select to_regclass('demo.v1') is not null, to_regclass('demo.v2') is null\" < /dev/null")" = "t|t" ] || fail "the dump is not the database before the migration"

step "a failed migration leaves the running release alone"
before="$(containers)"; release v3 3 migrate; refused; good
[ "$(containers)" = "$before" ] || fail "a container was replaced"

step "a broken api and a broken web go back completely, and are not tried again"
release v4 3 8080; V4="$(as 'cd; ~/vocuc/bin/vdocker image inspect --format "{{index .RepoDigests 0}}" $REG/vocuc-api:main')"; refused; good; before="$(containers)"; deploy; [ "$(containers)" = "$before" ] || fail "the broken release was tried twice"
release v5 3 3000; refused; good; before="$(containers)"; deploy; [ "$(containers)" = "$before" ] || fail "the broken release was tried twice"

step "the site returns after the engine restarts"
as 'systemctl --user restart docker'; wait_serves v2

step "clean up deletes the broken releases and nothing of others"
release v6 3; deploy; wait_serves v6
images="$(as '~/vocuc/bin/vdocker image ls --digests')"; echo "$images"; echo "v4: $V4"
if grep -qF "${V4#*@}" <<< "$images"; then echo "$images"; fail "the images of v4 were kept"; fi
as '~/vocuc/bin/vdocker image inspect registry:2 > /dev/null' || fail "the image of another container was deleted"

step "going back by hand without the registry, and staying there"
as '~/vocuc/bin/vdocker stop registry > /dev/null; ~/vocuc/bin/vocuc-deploy --rollback; ~/vocuc/bin/vdocker start registry > /dev/null'
wait_serves v2; for _ in $(seq 30); do if curl -fsS -o /dev/null "http://$REG/v2/"; then break; fi; sleep 1; done
deploy; good
release v7 3; deploy; wait_serves v7

step "no secret in the logs"
secrets="$(sudo cat "/home/$U/vocuc/prod/.env" | sed -n 's/^VOCUC_.*\(PASSWORD\|SECRET\)=//p')"
[ "$(wc -l <<< "$secrets")" = 5 ] || fail "expected five secrets"
if { sudo cat "/home/$U/vocuc/prod/deploy.log"; sudo journalctl _UID="$ID" --no-pager -o cat; } | grep -qF "$secrets"; then fail "a secret is in the logs"; fi

echo; echo "rootless deploy ok"
