#!/usr/bin/env bash
# Stops the agent and its containers. Keeps ~/vocuc/prod (configuration, secrets, dumps). With --purge only
# the dumps stay. The volume with the database is never deleted.
set -euo pipefail
die() { echo "uninstall: $*" >&2; exit 1; }
[ "$(id -u)" -ne 0 ] || die "do not run as root"
base="$HOME/vocuc"; root="$base/prod"
case "$#:${1:-}" in 0: | 1:--purge) ;; *) die "usage: uninstall.sh [--purge]" ;; esac

if [ -d "$root" ]; then
  exec 9> "$root/.lock"
  flock -n 9 || die "a deploy is running; nothing was changed"
fi
if [ -x "$base/bin/vdocker" ]; then
  # By the name of the project: it needs neither .env nor compose.yml.
  (cd "$base" && ./bin/vdocker compose --project-name vocuc down) || die "the containers could not be stopped; nothing was deleted"
fi
systemctl --user disable --now vocuc-deploy.timer 2> /dev/null || echo "uninstall: the timer was not installed"
rm -f "$HOME/.config/systemd/user/vocuc-deploy.service" "$HOME/.config/systemd/user/vocuc-deploy.timer"
systemctl --user daemon-reload
rm -f "$base/bin/vocuc-deploy"
if [ "${1:-}" = "--purge" ] && [ -d "$root" ]; then
  find "$root" -mindepth 1 -maxdepth 1 ! -name dumps -exec rm -rf -- {} +
fi
echo "uninstalled; the database is still in the volume vocuc_pgdata, dumps are in $root/dumps"
