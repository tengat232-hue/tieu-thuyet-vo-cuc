#!/usr/bin/env bash
# Installs or updates the deploy agent on the test-site host. Run as root from a checkout of the repo.
# This is the ONLY way the agent, the compose file or the config on the host change: CI can change
# which image runs, never what runs as root on the host (ADR-046).
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
# The script lives in /usr/local/bin so SELinux labels it bin_t (systemd may not execute files under /srv).
install -d -m 755 /srv/vocuc-test
install -m 755 "$here/vocuc-deploy.sh" /usr/local/bin/vocuc-test-deploy
restorecon /usr/local/bin/vocuc-test-deploy 2>/dev/null || true
rm -rf /srv/vocuc-test/bin
install -m 644 "$here/../placeholder/compose.yml" /srv/vocuc-test/compose.yml
[ -f /srv/vocuc-test/agent.conf ] || install -m 644 "$here/agent.conf.example" /srv/vocuc-test/agent.conf
install -m 644 "$here/vocuc-test-deploy.service" /etc/systemd/system/vocuc-test-deploy.service
install -m 644 "$here/vocuc-test-deploy.timer" /etc/systemd/system/vocuc-test-deploy.timer
systemctl daemon-reload
# Deploys are manual (ADR-046 amendment): the timer is installed but not enabled.
# Pass --auto to turn automatic deploys back on (owner decision only).
if [ "${1:-}" = "--auto" ]; then
  systemctl enable --now vocuc-test-deploy.timer
else
  systemctl disable --now vocuc-test-deploy.timer 2>/dev/null || true
fi
echo "installed; logs: journalctl -u vocuc-test-deploy  or  /srv/vocuc-test/deploy.log"
