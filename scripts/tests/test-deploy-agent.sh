#!/usr/bin/env bash
# Runs the deploy agent's scripts for real against a fake Docker engine and a throwaway HOME.
set -euo pipefail
cd "$(dirname "$0")/../.."
agent="$PWD/deploy/agent"
tmp="$(mktemp -d)"; trap 'rm -rf "$tmp"' EXIT
REPO=ghcr.io/tengat232-hue/vocuc-web
OLD="$REPO@sha256:old"; NEW="$REPO@sha256:new"

fail() { echo "FAIL $name: $*" >&2; cat "$tmp/out" >&2 || true; exit 1; }
ok() { echo "ok   $name"; }

# Fake engine: reads its behaviour from $FAKE, records `compose up` calls with the pinned image.
cat > "$tmp/vdocker" <<'S'
#!/usr/bin/env bash
set -euo pipefail
case "$*" in
  "info "*cpu=*)   echo "[$(cat "$FAKE/security")] cpu=$(cat "$FAKE/cpu")" ;;
  "info "*)        echo "[$(cat "$FAKE/security")]" ;;
  "pull "*)        ;;
  "image inspect"*RepoDigests*) cat "$FAKE/digest" ;;
  "image inspect"*) echo rev ;;
  "image prune"*)  ;;
  "compose "*" ps "*) cat "$FAKE/running" ;;
  "compose "*" up "*)
    image="$(grep '^VOCUC_WEB_IMAGE=' "$HOME/vocuc/test/state.env" | cut -d= -f2-)"
    echo "$image" >> "$FAKE/up"; echo cid > "$FAKE/running"
    ! grep -qxF "$image" "$FAKE/unhealthy" ;;
  *) echo "unexpected: $*" >&2; exit 9 ;;
esac
S
chmod +x "$tmp/vdocker"
mkdir "$tmp/bin" "$tmp/rootbin"
# shellcheck disable=SC2016  # these lines must expand inside the fake commands, not here
{
printf '#!/bin/sh\necho "$*" >> "$FAKE/systemctl"\n' > "$tmp/bin/systemctl"
printf '#!/bin/sh\ncat "$FAKE/linger"\n' > "$tmp/bin/loginctl"
printf '#!/bin/sh\n[ "$1" = -u ] && echo 0 || echo root\n' > "$tmp/rootbin/id"
}
chmod +x "$tmp"/bin/* "$tmp"/rootbin/*

reset() {  # a new user with a healthy rootless engine offering image NEW
  name="$1"; export HOME="$tmp/home-$1" FAKE="$tmp/fake-$1" XDG_RUNTIME_DIR="$tmp/run-$1"
  mkdir -p "$HOME" "$FAKE" "$XDG_RUNTIME_DIR"
  echo "name=seccomp,profile=builtin name=rootless" > "$FAKE/security"
  echo true > "$FAKE/cpu"; echo yes > "$FAKE/linger"; echo "$NEW" > "$FAKE/digest"
  : > "$FAKE/running"; : > "$FAKE/unhealthy"; : > "$FAKE/up"; : > "$FAKE/systemctl"
}
install_agent() { PATH="$tmp/bin:$PATH" VOCUC_VDOCKER="$tmp/vdocker" bash "$agent/install.sh" "$@" > "$tmp/out" 2>&1; }
installed() { install_agent "$@" || fail "install failed"; cp "$tmp/vdocker" "$HOME/vocuc/bin/vdocker"; }
deploy() { bash "$HOME/vocuc/bin/vocuc-test-deploy" > "$tmp/out" 2>&1; }
pin() { grep '^VOCUC_WEB_IMAGE=' "$HOME/vocuc/test/state.env" | cut -d= -f2-; }

reset every_script_refuses_root
installed
for s in install.sh uninstall.sh vocuc-deploy.sh vdocker; do
  if PATH="$tmp/rootbin:$tmp/bin:$PATH" VOCUC_VDOCKER="$tmp/vdocker" bash "$agent/$s" > "$tmp/out" 2>&1; then fail "$s ran as root"; fi
  grep -q "not run as root" "$tmp/out" || fail "$s failed for another reason"
done
[ ! -s "$FAKE/up" ] || fail "a container was started"
[ -f "$HOME/vocuc/bin/vocuc-test-deploy" ] || fail "uninstall removed files as root"
ok

reset install_checks_before_changing_anything
for case in security:name=seccomp cpu:false linger:no; do
  f="${case%%:*}"; good="$(cat "$FAKE/$f")"; echo "${case#*:}" > "$FAKE/$f"
  if install_agent; then fail "installed although $case"; fi
  [ -z "$(ls -A "$HOME")" ] || fail "changed the home folder although $case"
  echo "$good" > "$FAKE/$f"
done
ok

reset install_is_private_and_manual
installed
[ "$(stat -c %a "$HOME/vocuc" "$HOME/vocuc/test" "$HOME/vocuc/test/agent.conf" "$HOME/vocuc/test/compose.yml" | tr '\n' ' ')" = "700 700 600 600 " ] || fail "wrong modes"
if grep -q -- '--user enable' "$FAKE/systemctl"; then fail "the timer was enabled"; fi
if grep -qv '^--user' "$FAKE/systemctl"; then fail "a system unit was touched"; fi
sed -i 's/^WEB_PORT=.*/WEB_PORT=3001/' "$HOME/vocuc/test/agent.conf"; installed
grep -q '^WEB_PORT=3001$' "$HOME/vocuc/test/agent.conf" || fail "an update overwrote agent.conf"
installed --auto
grep -qx -- '--user enable --now vocuc-test-deploy.timer' "$FAKE/systemctl" || fail "--auto did not enable the timer"
ok

reset deploy_refuses_root_engine
installed; echo "name=seccomp" > "$FAKE/security"
if deploy; then fail "deployed on a root engine"; fi
[ ! -s "$FAKE/up" ] || fail "a container was started"
ok

reset deploy_pins_digest_once
installed; deploy || fail "deploy failed"
[ "$(pin)" = "$NEW" ] || fail "pinned $(pin)"
deploy || fail "second deploy failed"
[ "$(wc -l < "$FAKE/up")" -eq 1 ] || fail "an unchanged image was redeployed"
[ "$(stat -c %a "$HOME/vocuc/test/state.env")" = 600 ] || fail "state.env is readable by others"
ok

reset unhealthy_rolls_back_and_is_not_retried
installed; echo "$OLD" > "$FAKE/digest"; deploy || fail "first deploy failed"
echo "$NEW" > "$FAKE/digest"; echo "$NEW" > "$FAKE/unhealthy"; deploy || fail "agent crashed"
[ "$(tr '\n' ' ' < "$FAKE/up")" = "$OLD $NEW $OLD " ] || fail "order: $(cat "$FAKE/up")"
[ "$(pin)" = "$OLD" ] || fail "pinned $(pin) after rollback"
deploy || fail "agent crashed"
[ "$(wc -l < "$FAKE/up")" -eq 3 ] || fail "the bad image was retried"
ok

echo "deploy agent ok"
