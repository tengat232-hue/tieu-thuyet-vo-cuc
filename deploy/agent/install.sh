#!/usr/bin/env bash
# Installs or updates the deploy agent for the current user. Never run as root (ADR-046, amendment 2026-12-22).
# This is the ONLY way the agent, the compose file or the config on the host change: CI can change
# which image runs, never the scripts on the host.
set -euo pipefail
die() { echo "install: $*" >&2; exit 1; }
[ "$(id -u)" -ne 0 ] || die "do not run as root; run it as the deploy user"

here="$(cd "$(dirname "$0")" && pwd)"
base="$HOME/vocuc"; root="$base/prod"; units="$HOME/.config/systemd/user"
VDOCKER="${VOCUC_VDOCKER:-$here/vdocker}"

# Check everything before changing anything.
info="$("$VDOCKER" info --format '{{.SecurityOptions}} cpu={{.CPUCfsQuota}}' 2>/dev/null)" \
  || die "the rootless Docker engine is not running (README, First-time setup)"
case "$info" in *name=rootless*) ;; *) die "this Docker engine is not rootless" ;; esac
case "$info" in *cpu=true*) ;; *) die "CPU limits are not available to this user (README, First-time setup, step 1)" ;; esac
[ "$(loginctl show-user "$(id -un)" -p Linger --value)" = yes ] \
  || die "lingering is off, so containers would stop at logout (README, First-time setup, step 1)"

install -d -m 700 "$base" "$base/bin" "$root"
install -d "$units"
install -m 700 "$here/vdocker" "$base/bin/vdocker"
install -m 700 "$here/vocuc-deploy.sh" "$base/bin/vocuc-deploy"
install -m 600 "$here/../compose.yml" "$root/compose.yml"
install -d -m 700 "$root/dumps"
# PostgreSQL runs as another user inside its container and has to read these.
install -d -m 755 "$root/postgres" "$root/postgres/init"
install -m 644 "$here/../postgres/postgresql.conf" "$root/postgres/"
install -m 644 "$here"/../postgres/init/* "$root/postgres/init/"
[ -f "$root/agent.conf" ] || install -m 600 "$here/agent.conf.example" "$root/agent.conf"
install -m 644 "$here/vocuc-deploy.service" "$here/vocuc-deploy.timer" "$units/"
systemctl --user daemon-reload
# Deploys are manual (ADR-046 amendment): the timer is installed but not enabled.
# Pass --auto to turn automatic deploys back on (owner decision only).
if [ "${1:-}" = "--auto" ]; then
  systemctl --user enable --now vocuc-deploy.timer
else
  systemctl --user disable --now vocuc-deploy.timer 2>/dev/null || true
fi
echo "installed; logs: journalctl --user -u vocuc-deploy  or  $root/deploy.log"
