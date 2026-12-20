#!/usr/bin/env bash
# Stops the agent and the containers. Keeps /srv/vocuc-test (logs, state) unless --purge is given.
set -euo pipefail
systemctl disable --now vocuc-test-deploy.timer 2>/dev/null || true
rm -f /etc/systemd/system/vocuc-test-deploy.service /etc/systemd/system/vocuc-test-deploy.timer
systemctl daemon-reload
[ -f /srv/vocuc-test/compose.yml ] && docker compose -f /srv/vocuc-test/compose.yml --env-file /srv/vocuc-test/state.env down || true
[ "${1:-}" = "--purge" ] && rm -rf /srv/vocuc-test
echo "uninstalled"
