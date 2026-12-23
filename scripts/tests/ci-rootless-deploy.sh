#!/usr/bin/env bash
# Tests the production deploy path for real, on a throwaway GitHub machine: a user without sudo and
# without the docker group installs the agent on a rootless engine, deploys, updates, survives a
# broken release and an engine restart. It changes the machine, so it refuses to run anywhere else.
# shellcheck disable=SC1091,SC2016,SC2088  # quoted scripts expand later, in the deploy user's shell
set -euo pipefail
if [ "${GITHUB_ACTIONS:-}" != true ] || [ "${RUNNER_ENVIRONMENT:-}" != github-hosted ]; then
  echo "only on a GitHub-hosted machine, never on a server" >&2; exit 1
fi
cd "$(dirname "$0")/../.."
U=vocucdeploy; IMG=127.0.0.1:5000/vocuc-web

step() { echo; echo "== $*"; }
fail() { echo "FAIL: $*" >&2; exit 1; }
diagnose() {  # on any failure: versions and the logs of the deploy user's services
  local code=$?; [ "$code" -ne 0 ] || return 0
  { echo "== diagnosis (exit $code)"; docker --version; rootlesskit --version; uname -r
    sudo journalctl _UID="${ID:-0}" -n 80 --no-pager -o cat
    sudo tail -n 40 "/home/$U/vocuc/prod/deploy.log"; } >&2 || true
}
trap diagnose EXIT
as() {  # run a script as the deploy user, with that user's systemd session
  sudo -u "$U" env -i HOME="/home/$U" USER="$U" PATH=/usr/bin:/bin:/usr/sbin:/sbin IMG="$IMG" \
    XDG_RUNTIME_DIR="/run/user/$ID" DBUS_SESSION_BUS_ADDRESS="unix:path=/run/user/$ID/bus" \
    bash -euo pipefail -c "cd; $1"
}
serves() { [ "$(curl -fsS --max-time 5 http://127.0.0.1:3000/version.txt || true)" = "$1" ]; }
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
sudo install -D -m 644 deploy/agent/user-delegate.conf "/etc/systemd/system/user@$ID.service.d/50-vocuc.conf"
sudo systemctl daemon-reload
sudo loginctl enable-linger "$U"
for _ in $(seq 30); do [ -S "/run/user/$ID/bus" ] && break; sleep 1; done
sudo install -d -o "$U" -g "$U" "/home/$U/repo"
git archive HEAD deploy | sudo -u "$U" tar x -C "/home/$U/repo"

step "the deploy user has no way to root"
if as 'sudo -n true' 2> /dev/null; then fail "the deploy user has sudo"; fi
if as 'docker -H unix:///var/run/docker.sock ps' > /dev/null 2>&1; then fail "the deploy user can use the root engine"; fi

step "user part (step 2)"
as 'mkdir -p -m 700 ~/vocuc/docker-cli
    DOCKER_CONFIG=~/vocuc/docker-cli dockerd-rootless-setuptool.sh install --force > setup.log 2>&1 || { cat setup.log; exit 1; }
    repo/deploy/agent/install.sh'
# A registry inside the rootless engine stands in for GHCR.
as '~/vocuc/bin/vdocker run -d --name registry --restart unless-stopped -p 127.0.0.1:5000:5000 registry:2 > /dev/null
    sed -i "s#^IMAGE_web=.*#IMAGE_web=$IMG:main#; s/^WAIT_TIMEOUT=.*/WAIT_TIMEOUT=60/" ~/vocuc/prod/agent.conf'
release() { as "~/vocuc/bin/vdocker build -q --build-arg REVISION=$1 -t \$IMG:main repo/deploy/placeholder && ~/vocuc/bin/vdocker push -q \$IMG:main"; }
deploy() { as 'systemctl --user start vocuc-deploy.service' || fail "the deploy service failed"; }

step "first deploy"
release v1; deploy; wait_serves v1

step "not root on the host, and every limit of compose.yml is active"
CID="$(as '~/vocuc/bin/vdocker ps -q --filter label=com.docker.compose.service=web')"
PID="$(as "~/vocuc/bin/vdocker inspect -f '{{.State.Pid}}' $CID")"
HOST_UID="$(stat -c %u "/proc/$PID")"; CG="/sys/fs/cgroup$(cut -d: -f3 "/proc/$PID/cgroup")"
echo "container runs as host uid $HOST_UID; cpu.max=$(cat "$CG/cpu.max") memory.max=$(cat "$CG/memory.max") pids.max=$(cat "$CG/pids.max")"
[ "$HOST_UID" -ge 100000 ] || fail "container process runs as host uid $HOST_UID"
[ "$(cat "$CG/cpu.max") $(cat "$CG/memory.max") $(cat "$CG/pids.max")" = "20000 100000 67108864 64" ] || fail "wrong limits"
ss -ltnH | awk '{print $4}' | grep -qx '127.0.0.1:3000' || fail "port 3000 is not bound to 127.0.0.1 only"

step "update"
release v2; deploy; wait_serves v2
GOOD="$(as 'cat ~/vocuc/prod/state.env')"

step "a broken release rolls back and is not tried again"
as 'printf "FROM %s:main\nHEALTHCHECK --interval=1s --timeout=1s --start-period=0s --retries=2 CMD exit 1\n" "$IMG" | ~/vocuc/bin/vdocker build -q -t "$IMG:main" - && ~/vocuc/bin/vdocker push -q "$IMG:main"'
deploy; wait_serves v2
[ "$(as 'cat ~/vocuc/prod/state.env')" = "$GOOD" ] || fail "the pin did not return to the good image"
as 'grep -q "rolled back" ~/vocuc/prod/deploy.log' || fail "no rollback in the log"
deploy
[ "$(as 'grep -c "NOT healthy" ~/vocuc/prod/deploy.log')" = 1 ] || fail "the broken image was tried twice"

step "the site returns after the engine restarts"
as 'systemctl --user restart docker'; wait_serves v2

echo; echo "rootless deploy ok"
