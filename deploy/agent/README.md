# Deploy agent (production server)

**The production server only runs released versions. It is never used for tests** (owner decision 2026-12-22, DEPLOYMENT §13). The whole path below is tested on a GitHub machine by the CI job "deploy without root (real engine)": install, deploy, update, a broken release that must roll back, and an engine restart.

**Nothing here runs as root** (owner decision 2026-12-22). The agent and the containers run as the deploy user (`opc` today) on that user's own **rootless** Docker engine. The scripts refuse to run as root or on a root engine.

**Deploys are manual** (owner decision 2026-12-20, ADR-046 amendment). A merge to `main` builds nothing and deploys nothing. To deploy:
1. GitHub → Actions → **release** → *Run workflow* on `main` (builds and pushes the image; refuses a commit whose CI has not passed).
2. On the server, as the deploy user: `systemctl --user start vocuc-deploy.service` (pulls once, health-checks, rolls back on failure).

How the pieces work:
1. `release.yml` builds the arm64 image on GitHub and pushes it to GHCR as `:main` and `:sha-<commit>`, with a build-provenance attestation.
2. The deploy service runs `~/vocuc/bin/vocuc-deploy`.
   - It pulls `:main`. If the digest changed, it pins the new digest in `~/vocuc/prod/state.env` and recreates the service.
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
dnf install docker-ce-rootless-extras          # already installed on this server
loginctl enable-linger opc                     # already on for opc; keeps containers running after logout
install -D -m 644 deploy/agent/user-delegate.conf /etc/systemd/system/user@1000.service.d/50-vocuc.conf
systemctl daemon-reload
```

No reboot is needed (checked on this server, 2026-12-22). If the user's engine is already running, make it see the CPU setting, as that user: `systemctl --user daemon-reexec && systemctl --user restart docker`.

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
C="$HOME/vocuc/bin/vdocker compose -f $HOME/vocuc/prod/compose.yml --env-file $HOME/vocuc/prod/state.env"
```

| Task | Command |
|---|---|
| Install or update the agent | `deploy/agent/install.sh` from a checkout |
| Deploy now | `systemctl --user start vocuc-deploy.service` |
| Logs | `journalctl --user -u vocuc-deploy -n 50` or `~/vocuc/prod/deploy.log` |
| Status | `$C ps` |
| Roll back by hand | set `VOCUC_WEB_IMAGE=ghcr.io/tengat232-hue/vocuc-web@sha256:<old>` in `state.env`, then `$C up -d --wait web` |
| Automatic deploys (off) | `systemctl --user enable --now vocuc-deploy.timer` turns them on; `systemctl --user disable --now vocuc-deploy.timer` turns them off |
| Remove everything | `deploy/agent/uninstall.sh --purge` |

Always use `~/vocuc/bin/vdocker`. Plain `docker` talks to the system engine, which runs as root.

The GHCR package `vocuc-web` must be **public** so that the server can pull it without a token.

## Moving the live site from the old root agent

Each step needs the owner's go-ahead. The site is down for a few seconds between steps 2 and 3.

1. Finish the setup above, then download the image in advance: `~/vocuc/bin/vdocker pull ghcr.io/tengat232-hue/vocuc-web:main`.
2. Stop the old container on the root engine:
   ```sh
   sudo docker compose -f /srv/vocuc-test/compose.yml --env-file /srv/vocuc-test/state.env stop
   ```
3. Start the new one: `systemctl --user start vocuc-deploy.service`.
4. Check the public site. **To go back:** `$C stop`, then the command of step 2 with `start` in place of `stop`.
5. After a few good days, remove the old agent as root: run `deploy/agent/uninstall.sh --purge` **from commit `a3c59aa`**, the last version that manages the root agent.
