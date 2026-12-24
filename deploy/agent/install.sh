#!/usr/bin/env bash
# Installs or updates the deploy agent for the current user. Never run as root (ADR-046, amendment 2026-12-22).
# This is the ONLY way the agent, the compose file or the PostgreSQL settings on the host change: CI can change
# which image runs, never the scripts on the host. It starts nothing: a changed compose.yml is applied by the
# next deploy. An existing .env or agent.conf is never touched.
set -euo pipefail
die() { echo "install: $*" >&2; exit 1; }
[ "$(id -u)" -ne 0 ] || die "do not run as root; run it as the deploy user"

here="$(cd "$(dirname "$0")" && pwd)"
base="$HOME/vocuc"; root="$base/prod"; units="$HOME/.config/systemd/user"
VDOCKER="${VOCUC_VDOCKER:-$here/vdocker}"

# Check everything before changing anything.
for f in compose.yml postgres/postgresql.conf postgres/init; do [ -e "$here/../$f" ] || die "deploy/$f is missing in this checkout"; done
info="$("$VDOCKER" info --format '{{.SecurityOptions}} cpu={{.CPUCfsQuota}}' 2>/dev/null)" \
  || die "the rootless Docker engine is not running (README, First-time setup)"
case "$info" in *name=rootless*) ;; *) die "this Docker engine is not rootless" ;; esac
case "$info" in *cpu=true*) ;; *) die "CPU limits are not available to this user (README, First-time setup, step 1)" ;; esac
[ "$(loginctl show-user "$(id -un)" -p Linger --value)" = yes ] \
  || die "lingering is off, so containers would stop at logout (README, First-time setup, step 1)"

put() {  # put MODE SOURCE TARGET: the target is the old file or the new one, never half of it
  install -m "$1" -- "$2" "$3.new"
  mv -f -- "$3.new" "$3"
}

install -d -m 700 "$base" "$base/bin" "$root"
install -d "$units"
put 700 "$here/vdocker" "$base/bin/vdocker"
put 700 "$here/vocuc-deploy.sh" "$base/bin/vocuc-deploy"
# Not secret, and read by the container's own user, who is "others" here. ~/vocuc keeps other users out.
install -d -m 755 "$root/postgres" "$root/postgres/init"
put 644 "$here/../postgres/postgresql.conf" "$root/postgres/postgresql.conf"
for f in "$root"/postgres/init/*; do   # a script that a newer version no longer has must not run on a new database
  if [ -f "$f" ] && [ ! -f "$here/../postgres/init/${f##*/}" ]; then rm -f -- "$f"; fi
done
for f in "$here"/../postgres/init/*; do put 644 "$f" "$root/postgres/init/${f##*/}"; done
put 600 "$here/../compose.yml" "$root/compose.yml"
[ -f "$root/agent.conf" ] || put 600 "$here/agent.conf.example" "$root/agent.conf"
put 644 "$here/vocuc-deploy.service" "$units/vocuc-deploy.service"
put 644 "$here/vocuc-deploy.timer" "$units/vocuc-deploy.timer"
systemctl --user daemon-reload
# Deploys are manual (ADR-046 amendment): the timer is installed but not enabled.
# Pass --auto to turn automatic deploys back on (owner decision only).
if [ "${1:-}" = "--auto" ]; then
  systemctl --user enable --now vocuc-deploy.timer
else
  systemctl --user disable --now vocuc-deploy.timer 2>/dev/null || echo "install: the timer was not enabled before"
fi

grep -q '^IMAGE_api=' "$root/agent.conf" || echo "TO DO: $root/agent.conf is from an older version (deploy/README.md, \"From the placeholder\")"
[ -f "$root/.env" ] || echo "TO DO: $root/.env does not exist yet (deploy/README.md, \"First installation\")"
[ -x "$base/bin/cosign" ] || echo "TO DO: cosign is not installed yet (deploy/README.md, \"First installation\")"
echo "installed; logs: journalctl --user -u vocuc-deploy  or  $root/deploy.log"
