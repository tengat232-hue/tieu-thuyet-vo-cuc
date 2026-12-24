# Deploy agent

This file says how the agent works, and how to set up the engine once. **Installing, updating, going back and restoring: [`../README.md`](../README.md).**

**The production server only runs released versions. It is never used for tests** (owner decision 2026-12-22, DEPLOYMENT §13). The CI job "deploy without root (real engine)" tests the whole path on a GitHub machine: install, deploy, migration, a broken release and a broken configuration that must go back, an engine restart, and `--rollback`.

**Nothing here runs as root** (owner decision 2026-12-22). The agent and the containers run as the deploy user on that user's own **rootless** Docker engine. The scripts refuse to run as root or on a root engine.

**Deploys are manual** (owner decision 2026-12-20, ADR-046 amendment). A merge to `main` builds nothing and deploys nothing. The timer (every 60 s) is installed but **disabled**; `install.sh --auto` turns it on (owner decision only).

## What a deploy does

A *release* is the pair of api and web images of one commit. The *configuration* is the pair `.env` + `compose.yml`.

1. It copies the live `.env` and `compose.yml` to `saved/`, and works only with the copies.
2. It pulls both images. If they are not from the same commit yet, it stops, and changes nothing.
3. If nothing is new, it stops. If the release is new, `cosign` must prove that `release.yml` on `main` of this repository built both images. Until then nothing of them runs.
4. It starts the database, if it does not run.
5. `vocuc check`: if migrations are missing, it takes a dump, reads it back completely, and runs `vocuc migrate`. The old release keeps running.
6. It replaces `postgres`, then `api` and `worker`, then `web`, each time waiting until they are healthy.
7. Only then it writes `state.env`. If a container is not healthy, all of them go back to the release **and** the configuration of `state.env`.
8. It loads the home page and up to 20 stories once, and deletes old images and copies of this project. It keeps those of 5 releases, so that going back needs no network.

It can be killed at any moment: `state.env` always names one complete state, and the next start completes.

| File in `~/vocuc/prod` | Content |
|---|---|
| `.env`, `compose.yml` | the live files. The agent reads them and never changes them |
| `agent.conf` | the names of the images, time limits, number of dumps |
| `state.env` | what is in use: two digests, and the names of the two copies in `saved/` |
| `saved/` | copies of `.env` and `compose.yml`, named by their SHA-256. **They hold secrets, like `.env`.** Do not edit |
| `history` | one line per release that became healthy |
| `bad-releases`, `not-applied` | what failed, and is not tried again |
| `in-progress` | exists while containers are being replaced |
| `dumps/` | the database before each migration (the newest `KEEP_DUMPS`) |
| `deploy.log` | what happened. Never holds a secret |

**Security properties:**
- GitHub holds no SSH key and no credential for the server; the server only pulls public images.
- An image whose origin is not proven never runs, and no option skips that. The agent does not install or update `cosign`; you do (`../README.md`).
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

As the deploy user. More, with explanations: [`../README.md`](../README.md).

| Task | Command |
|---|---|
| Install or update the agent | `deploy/agent/install.sh` from a checkout |
| Deploy now | `systemctl --user start vocuc-deploy.service` (exit 1 if it failed) |
| Logs | `journalctl --user -u vocuc-deploy -n 50` or `~/vocuc/prod/deploy.log` |
| Status | `~/vocuc/bin/vdocker ps -a` |
| Go back one release | `~/vocuc/bin/vocuc-deploy --rollback` |
| Automatic deploys (off) | `systemctl --user enable --now vocuc-deploy.timer` turns them on; `systemctl --user disable --now vocuc-deploy.timer` turns them off |
| Stop everything, remove the agent | `deploy/agent/uninstall.sh`; with `--purge` also the configuration and its secrets. The database volume and the dumps always stay |

Always use `~/vocuc/bin/vdocker`. Plain `docker` talks to the system engine, which runs as root.

The GHCR packages `vocuc-api` and `vocuc-web` must be **public** so that the server can pull them without a token.

## Moving the live site from the old root agent

Each step needs the owner's go-ahead. The site is down between steps 2 and 3, for as long as the first deploy takes.

1. Finish the setup above and "First installation" in [`../README.md`](../README.md), up to the first deploy. Download the images in advance: `~/vocuc/bin/vdocker pull ghcr.io/tengat232-hue/vocuc-api:main`, and the same for `vocuc-web`.
2. Stop the old container on the root engine:
   ```sh
   sudo docker compose -f /srv/vocuc-test/compose.yml --env-file /srv/vocuc-test/state.env stop
   ```
3. Start the new one: `systemctl --user start vocuc-deploy.service`.
4. Check the public site. **To go back:** `~/vocuc/bin/vdocker stop vocuc-web-1 vocuc-worker-1 vocuc-api-1 vocuc-postgres-1`, then the command of step 2 with `start` in place of `stop`.
5. After a few good days, remove the old agent as root: run `deploy/agent/uninstall.sh --purge` **from commit `a3c59aa`**, the last version that manages the root agent.
