#!/usr/bin/env bash
# Stops the agent and its containers. Keeps ~/vocuc/test (logs, state, secrets) unless --purge is given.
set -euo pipefail
[ "$(id -u)" -ne 0 ] || { echo "uninstall: do not run as root" >&2; exit 1; }
base="$HOME/vocuc"; root="$base/test"
systemctl --user disable --now vocuc-test-deploy.timer 2>/dev/null || true
rm -f "$HOME/.config/systemd/user/vocuc-test-deploy.service" "$HOME/.config/systemd/user/vocuc-test-deploy.timer"
systemctl --user daemon-reload
if [ -f "$root/compose.yml" ] && [ -f "$root/state.env" ]; then
  "$base/bin/vdocker" compose -f "$root/compose.yml" --env-file "$root/agent.conf" --env-file "$root/state.env" down || true
fi
rm -f "$base/bin/vocuc-test-deploy"
if [ "${1:-}" = "--purge" ]; then rm -rf "$root"; fi
echo "uninstalled"
