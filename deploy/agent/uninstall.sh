#!/usr/bin/env bash
# Stops the agent and the containers. Keeps /srv/vocuc-test (logs, state) unless --purge is given.
set -euo pipefail
systemctl disable --now vocuc-test-deploy.timer 2>/dev/null || true
rm -f /usr/local/bin/vocuc-test-deploy /etc/systemd/system/vocuc-test-deploy.service /etc/systemd/system/vocuc-test-deploy.timer
systemctl daemon-reload
if [ -f /srv/vocuc-test/compose.yml ]; then
  docker compose -f /srv/vocuc-test/compose.yml --env-file /srv/vocuc-test/state.env down || true
fi
if [ "${1:-}" = "--purge" ]; then rm -rf /srv/vocuc-test; fi
echo "uninstalled"
