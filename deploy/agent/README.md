# Deploy agent (test site)

**Deploys are manual** (owner decision 2026-12-20, ADR-046 amendment). A merge to `main` builds nothing and deploys nothing. To deploy:
1. GitHub → Actions → **release** → *Run workflow* (builds and pushes the image).
2. On the server: `systemctl start vocuc-test-deploy.service` (pulls once, health-checks, rolls back on failure).

The timer below is installed but **disabled**; `install.sh --auto` would turn automatic deploys back on.

How the pieces work (originally every merge was deployed automatically):

1. `release.yml` builds the arm64 image on GitHub and pushes it to GHCR as `:main` and `:sha-<commit>`, with a build-provenance attestation.
2. On the server, `vocuc-test-deploy.timer` runs `vocuc-deploy.sh` every 60 s.
   - It pulls `:main`. If the digest changed, it pins the new digest in `/srv/vocuc-test/state.env` and recreates the service.
   - It waits for the container health check. If the check fails, it restores the previous digest.
3. `release.yml` then polls `https://thuvienvocuc.duckdns.org/version.txt` until it shows the merged commit, so a green workflow means "live".

**Security properties:**
- GitHub holds no SSH key and no credential for the server; the server only pulls public images.
- CI can change which image runs, but not the agent, the compose file or the host configuration. Those change only by running `install.sh` on the server, which needs the owner's go-ahead.
- Containers run read-only, with all capabilities dropped and `no-new-privileges`, bound to `127.0.0.1`, with memory, CPU and PID limits.

## Operate

| Task | Command (as root on the server) |
|---|---|
| Install or update the agent | `deploy/agent/install.sh` from a checkout |
| Deploy now | `systemctl start vocuc-test-deploy.service` |
| Logs | `journalctl -u vocuc-test-deploy -n 50` or `/srv/vocuc-test/deploy.log` |
| Status | `docker compose -f /srv/vocuc-test/compose.yml --env-file /srv/vocuc-test/state.env ps` |
| Roll back by hand | set `VOCUC_WEB_IMAGE=ghcr.io/tengat232-hue/vocuc-web@sha256:<old>` in `state.env`, then `docker compose … up -d --wait web` |
| Automatic deploys (off) | `systemctl enable --now vocuc-test-deploy.timer` turns them on; `systemctl disable --now vocuc-test-deploy.timer` turns them off |
| Remove everything | `deploy/agent/uninstall.sh --purge` |

The GHCR package `vocuc-web` must be **public** so that the server can pull it without a token.
