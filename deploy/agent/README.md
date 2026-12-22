# Deploy agent (test site)

**Nothing here runs as root** (owner decision 2026-12-22). The agent and the containers run as the deploy user (`opc` on the test site) on that user's own **rootless** Docker engine. The scripts refuse to run as root or on a root engine.

**Deploys are manual** (owner decision 2026-12-20, ADR-046 amendment). A merge to `main` builds nothing and deploys nothing. To deploy:
1. GitHub → Actions → **release** → *Run workflow* (builds and pushes the image).
2. On the server, as the deploy user: `systemctl --user start vocuc-test-deploy.service` (pulls once, health-checks, rolls back on failure).

How the pieces work:
1. `release.yml` builds the arm64 image on GitHub and pushes it to GHCR as `:main` and `:sha-<commit>`, with a build-provenance attestation.
2. The deploy service runs `~/vocuc/bin/vocuc-test-deploy`.
   - It pulls `:main`. If the digest changed, it pins the new digest in `~/vocuc/test/state.env` and recreates the service.
   - It waits for the container health check. If the check fails, it restores the previous digest and does not retry the bad one.
3. The timer (every 60 s) is installed but **disabled**; `install.sh --auto` turns it on (owner decision only).

**Security properties:**
- GitHub holds no SSH key and no credential for the server; the server only pulls public images.
- CI can change which image runs, but not the agent, the compose file or the host configuration. Those change only by running `install.sh` on the server, which needs the owner's go-ahead.
- Containers run read-only, with all capabilities dropped and `no-new-privileges`, bound to `127.0.0.1`, with memory, CPU and PID limits.
- Root inside a container is the deploy user outside it, never the host's root. The limit of this protection is in DEPLOYMENT §8.

## First-time setup

**Step 1, as root, once, with the owner's approval** (replace `opc` and `1000` for another user):

```sh
dnf install docker-ce-rootless-extras          # already installed on the test site
loginctl enable-linger opc                     # already on for opc; keeps containers running after logout
install -D -m 644 deploy/agent/user-delegate.conf /etc/systemd/system/user@1000.service.d/50-vocuc.conf
systemctl daemon-reload
```

The CPU setting may only take effect after `systemctl restart user@1000.service` or a reboot. That restart **stops everything the user runs as a user service**, so choose the moment.

**Step 2, as the deploy user:**

```sh
mkdir -p -m 700 ~/vocuc/docker-cli
DOCKER_CONFIG=~/vocuc/docker-cli dockerd-rootless-setuptool.sh install --force
deploy/agent/install.sh
```

- `DOCKER_CONFIG` keeps the user's normal `docker` command unchanged.
- `--force` only skips the warning that the system Docker engine is also running.
- `install.sh` checks the engine, lingering and CPU limits first, and changes nothing if one is missing.

## Operate

As the deploy user. In the commands below, `$C` is:

```sh
C="$HOME/vocuc/bin/vdocker compose -f $HOME/vocuc/test/compose.yml --env-file $HOME/vocuc/test/agent.conf --env-file $HOME/vocuc/test/state.env"
```

| Task | Command |
|---|---|
| Install or update the agent | `deploy/agent/install.sh` from a checkout |
| Deploy now | `systemctl --user start vocuc-test-deploy.service` |
| Logs | `journalctl --user -u vocuc-test-deploy -n 50` or `~/vocuc/test/deploy.log` |
| Status | `$C ps` |
| Roll back by hand | set `VOCUC_WEB_IMAGE=ghcr.io/tengat232-hue/vocuc-web@sha256:<old>` in `state.env`, then `$C up -d --wait web` |
| Automatic deploys (off) | `systemctl --user enable --now vocuc-test-deploy.timer` turns them on; `systemctl --user disable --now vocuc-test-deploy.timer` turns them off |
| Remove everything | `deploy/agent/uninstall.sh --purge` |

Always use `~/vocuc/bin/vdocker`. Plain `docker` talks to the system engine, which runs as root.

The GHCR package `vocuc-web` must be **public** so that the server can pull it without a token.

## Moving the live site from the old root agent

Each step needs the owner's go-ahead. The site is down only for the few seconds of step 3.

1. After the setup above, set `WEB_PORT=3001` in `~/vocuc/test/agent.conf` and deploy. The new stack now runs beside the old one.
2. Check `curl http://127.0.0.1:3001/version.txt`, and reboot-test if possible.
3. Stop the old container (root engine), then move the new one to the port nginx uses:
   ```sh
   sudo docker compose -f /srv/vocuc-test/compose.yml --env-file /srv/vocuc-test/state.env stop
   sed -i 's/^WEB_PORT=.*/WEB_PORT=3000/' ~/vocuc/test/agent.conf
   $C up -d --wait web
   ```
4. Check the public site. **To go back:** `$C stop`, then the first command of step 3 with `start` in place of `stop`.
5. After a few good days, remove the old agent as root: run `deploy/agent/uninstall.sh --purge` **from commit `a3c59aa`**, the last version that manages the root agent.
