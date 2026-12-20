#!/usr/bin/env bash
# Installs or updates the deploy agent on the test-site host. Run as root from a checkout of the repo.
# This is the ONLY way the agent, the compose file or the config on the host change: CI can change
# which image runs, never what runs as root on the host (ADR-046).
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
install -d -m 755 /srv/vocuc-test /srv/vocuc-test/bin
install -m 755 "$here/vocuc-deploy.sh" /srv/vocuc-test/bin/vocuc-deploy.sh
install -m 644 "$here/../compose.yml" /srv/vocuc-test/compose.yml
[ -f /srv/vocuc-test/agent.conf ] || install -m 644 "$here/agent.conf.example" /srv/vocuc-test/agent.conf
install -m 644 "$here/vocuc-test-deploy.service" /etc/systemd/system/vocuc-test-deploy.service
install -m 644 "$here/vocuc-test-deploy.timer" /etc/systemd/system/vocuc-test-deploy.timer
systemctl daemon-reload
systemctl enable --now vocuc-test-deploy.timer
echo "installed; logs: journalctl -u vocuc-test-deploy  or  /srv/vocuc-test/deploy.log"
