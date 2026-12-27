# Tiểu Thuyết Vô Cực v2 — Deployment on the Production VPS

Status: DRAFT for owner approval (workflow gate (f)). Design only: nothing on the server is changed until the owner approves each step marked **[approval]**.

This document describes the **actual** production machine and how the project deploys onto it. It overrides the generic assumptions elsewhere where they differ (the machine is shared, nginx already owns ports 80/443, and there is more RAM and disk than first assumed but less of it free).

## 1. Machine snapshot (inspected 2026-12-19, read-only)

| Item | Value | Consequence |
|---|---|---|
| Host | Oracle Cloud VM, Oracle Linux 9.8, kernel 6.12 UEK, aarch64 | All images must be `linux/arm64` |
| CPU | 3 × Ampere (Neoverse-N1) cores, load ≈ 0.05 | Mostly idle today; never compile on this machine (§6) |
| RAM | 16 GB total, **≈ 6.3 GB already used** by other services; 4 GB swap file | **≈ 9.7 GB available** → project budget ≈ 6 GB (§4) |
| Disk | 136 GB XFS root (111 GB free), Oracle block volume (network-attached) | Plenty of space; I/O is network storage → tune Postgres for it (§5.3) |
| Reverse proxy | **Host nginx 1.20 on 80/443**, certbot certificates, serving 4 other domains plus a default server | No Caddy; the project plugs into nginx (§3) |
| Existing site | `thuvienvocuc.duckdns.org` → `127.0.0.1:3000` (nothing listening today); certificate expired 2026-12-18 and was **renewed 2026-12-19** (valid to 2027-03-19) | **Decided 2026-12-22: production address until the real domain exists (§13)** |
| Global nginx limits | `edge_general` 20 req/s per IP, `edge_conn` 40 connections per IP | Break behind Cloudflare unless the real IP is restored (§3.2) |
| Docker | Engine 29, Compose v5, cgroup v2, `json-file` logs **without rotation**, no `daemon.json` | Set log limits per service in Compose (§5.1) |
| Security | SELinux **enforcing**, firewalld active (22, 80, 443, 51820/udp open) | Volume labels needed (§5.1); no firewall change needed |
| Kernel | THP `always`, swappiness 60, overcommit 0 | Tune for Postgres (§7) **[approval]** |
| Clock | UTC, NTP synchronized | Keep UTC on the server; the app displays Asia/Ho_Chi_Minh |
| Other workloads | AI-agent services (an agent gateway in Docker using ≈ 3.9 GB with no memory limit, fleet agent/hub, an API proxy, others), some running as root | Noisy-neighbour and data-access risk (§8) |
| Monitoring | Performance Co-Pilot (`pmcd`, `pmlogger`) already running | Reuse it; add no monitoring stack (§9) |

Ports in use on the host: 22, 80, 443 (public); 4330, 8877, 8899, 18789, 44321 and several ephemeral ports (localhost). **Project ports: 3000 (Next.js) and 8080 (API), both free, both bound to 127.0.0.1 only.** PostgreSQL and the worker publish no ports at all.

## 2. Target layout on this machine

```
Internet ─▶ Cloudflare (free) ─▶ host nginx :443 (shared with the other sites)
                                    │ server block: <project domain>
                                    ├─ /          ─▶ 127.0.0.1:3000  next (container)
                                    └─ /api/v1/   ─▶ 127.0.0.1:8080  api  (container)
Docker Compose project "vocuc" (own bridge network, no public ports):
  next ── api ── postgres
  worker ───────┘   (jobs, scheduler, media processing, emails, backups trigger)
Host: ~/vocuc/{test,prod}/{compose.yml, .env (600)} of the deploy user — compose file and nginx template come from deploy/ in the repo
Named volumes: vocuc_pg, vocuc_isr, vocuc_media (no Redis — ADR-005)
```

Design decisions:
- **Nothing of this project runs as root (owner, 2026-12-22).** The stack runs on a **rootless Docker engine** owned by the deploy user (`opc` today), set up as in `deploy/agent/README.md`. The system Docker engine and the `docker` group are never used: both are root-equivalent. Measured on this host: container processes run as UID 100100, and root inside a container maps to `opc`, not to root.
- **What still needs root**, each step only with the owner's approval: the nginx server block, certificates, and one systemd setting that allows CPU limits (`deploy/agent/user-delegate.conf`).
- **Container → host traffic differs in rootless mode** (tested 2026-12-22). `host.docker.internal:host-gateway` is refused, and the host's loopback is unreachable, which is what we want. The host's own private address works, and the host sees the connection as coming from **itself**, not from the Compose network. This decides how the worker reaches the refresh listener (M0-20, M0-21).
- **Host nginx is the origin proxy** (replaces Caddy from earlier drafts). One proxy for the whole machine; certbot keeps working for every site.
- Containers reach nothing public; the host reaches `next` and `api` through ports published on `127.0.0.1` only. Docker-published ports bypass firewalld, so **never** publish on `0.0.0.0`.
- Object storage starts as a named volume (`vocuc_media`) behind the `ObjectStore` port. Files are served by the API's static-file handler at `/media/` and cached by nginx and Cloudflare — host nginx does **not** read the volume directly, because with SELinux enforcing the host web server cannot read container-labelled files without a custom policy. Moving media to R2 later is a configuration change (ARCHITECTURE §10).

## 3. nginx (host) — new server block for the project

### 3.1 Domain and TLS
- **Blocker: a real domain is required.** DuckDNS subdomains cannot be added to Cloudflare (Cloudflare must control the whole zone), so the CDN design (ARCHITECTURE §6.1) needs the owner to register a domain (`.vn` or `.com`) and point its nameservers to Cloudflare. **[owner decision]**
- Until the domain exists, the project runs on `thuvienvocuc.duckdns.org` **without** Cloudflare (§13).
- TLS between Cloudflare and nginx: Cloudflare SSL mode **Full (strict)** with a **Cloudflare Origin Certificate** on nginx (long-lived, no renewal job). Certbot continues to serve the other sites unchanged.

### 3.2 Real client IP and rate limits (critical)
Behind Cloudflare every request arrives from a Cloudflare address. With the global per-IP limits (20 req/s, 40 connections), **all readers would share one bucket and the site would return 429 at peak.** In the project's server block only (other sites unaffected):
- `set_real_ip_from` for each Cloudflare IPv4/IPv6 range + `real_ip_header CF-Connecting-IP`, so `$remote_addr` is the reader's IP. The range list is kept in a separate include file refreshed by a weekly job from Cloudflare's published list.
- Own limit zones for the project instead of `edge_general`/`edge_conn`: page traffic generous per IP (mobile carriers put many Vietnamese users behind one IP — SECURITY.md §3), stricter zones for `/api/v1/auth/*` and write endpoints. Indicative: pages 10 req/s burst 60; API writes 5 req/s burst 10; connections 100 per IP.
- **Origin lock without the firewall:** ports 80/443 must stay open to everyone because other sites share them, so a "firewall to Cloudflare only" rule cannot be applied on this host. Instead the project's server block returns 403 when the *connecting* address (`$realip_remote_addr`) is not a Cloudflare range (a `geo` map), switchable off for the origin-only load test and emergencies.

### 3.3 Proxying, caching and resilience
- `/` → `next`, `/api/v1/` → `api`, `/media/` → `api` static-file handler, cached by nginx for 30 days (immutable file names, hotlink check), keepalive upstreams, HTTP/2, gzip (Cloudflare adds Brotli at the edge).
- **nginx micro-cache as a safety net** (nginx, unlike Caddy, has a built-in cache): public pages only, valid for 1 h (chapter), 10 min (story, rankings) or 60 s (home), refreshed by events (ALGORITHMS-MATH §1, M0-21), bypass when a session cookie is present, `proxy_cache_use_stale error timeout updating http_500 http_502 http_503 http_504` and `proxy_cache_lock on`. Effects: during a Next.js restart or crash readers still get the last good page, and a burst of misses for the same new chapter produces one request to Next.js, not hundreds. A published change is visible within seconds, because the worker replaces the stored page; if that refresh is lost, the times above are the limit. Cache size cap 1 GB on disk.
- Maintenance page: static HTML served by nginx when both `next` and the micro-cache have nothing (`error_page 502 503 504`).
- Security headers (CSP, HSTS, `X-Content-Type-Options`, `Referrer-Policy`) set in this server block (they were assigned to Caddy before).

## 4. Resource budget on this shared machine

Free today ≈ 9.7 GB RAM; other services keep their share plus room to grow.

| Service | CPU limit | Memory limit | Settings |
|---|---|---|---|
| next | 1.0 | 1.5 GB | Next.js standalone output; Node heap cap ≈ 1 GB; page cache of at most 2 GB (M0-17a) on the `isr_cache` volume, so restarts keep it |
| api | 0.7 | 512 MB | DB pool 10 |
| postgres | 0.7 | 3 GB | see §5.3; `oom_score_adj` lowered so the kernel kills other processes before Postgres |
| worker | 0.3 | 384 MB | jobs, scheduler, libvips image processing (bounded to 2 images at once), backup trigger (WAL-G runs inside the postgres container) |
| **Project total** | **2.7** | **≈ 5.4 GB** | nginx is shared and already running; no Redis in v1 (ADR-005) — when added later (ADR-027) it takes 256–512 MB from the margin |

Remaining ≈ 4.3 GB is the margin for the other services and spikes. **Main risk:** the agent gateway container has no memory limit (≈ 3.9 GB today). If it grows, the kernel's out-of-memory killer may pick a project container. Mitigations: lowered `oom_score_adj` for Postgres (above), and the owner may cap the gateway's memory **[owner decision; not part of this project]**.

CPU limits sum to 2.7 of 3 cores; other services are mostly idle today, but they are not under the project's control — revisit after the Phase 5 load test.

## 5. Docker Compose design

### 5.1 Rules for every service
- Images pulled from GitHub Container Registry (`ghcr.io/<owner>/vocuc-*`), pinned by version tag + digest, `linux/arm64`.
- `restart: unless-stopped`, a `healthcheck`, and `depends_on: condition: service_healthy` (api and worker wait for postgres; next waits for api).
- **The API image has no shell and no curl**, so its health check is `vocuc healthcheck` (M0-20).
- **Stop time:** `stop_grace_period` ≥ 30 s for api and worker, ≥ 60 s for postgres. Docker's default of 10 s would cut off the last write of read counts.
- **Client address:** requests from the host reach the api from the network's gateway address, so that address is `VOCUC_TRUSTED_PROXY`.
- **Log rotation per service**: `json-file` with `max-size: 10m`, `max-file: 3`. Set in Compose, not in `/etc/docker/daemon.json`: changing the daemon config would require restarting Docker and therefore the other workloads.
- **SELinux:** prefer named volumes; any bind mount gets the `:Z` (private) label, otherwise containers get "permission denied" under enforcing mode.
- Secrets only via `~/vocuc/{test,prod}/.env` (deploy user, mode 600), never in the image or the repo; `.env.example` documents every variable.
- Run containers as non-root users inside the images; read-only root filesystem where possible (`api`, `next`), `no-new-privileges`.
- One project network; `postgres` and `worker` attached only to it, no `ports:` entries.

### 5.2 Startup on boot
The rootless engine is a systemd **user** service. It starts at boot because lingering is on for the deploy user (`loginctl show-user opc -p Linger`), and `restart: unless-stopped` then brings the stack back.

### 5.3 PostgreSQL settings for a 3 GB container on network block storage
`shared_buffers 1GB` · `effective_cache_size 2GB` · `work_mem 8MB` · `maintenance_work_mem 128MB` · `max_connections 50` · `random_page_cost 1.1` · `effective_io_concurrency 100` · `wal_compression on` · `checkpoint_timeout 15min` · `max_wal_size 2GB` · `statement_timeout 5s` for the API role · `idle_in_transaction_session_timeout 30s`. No connection pooler needed at this size (API pool 20 + jobs).

## 6. Build and deploy pipeline

**Never build on the server.** Compiling Rust and building Next.js would use all 3 cores and several GB of RAM for minutes, starving the live site and the other workloads.

1. **CI (GitHub Actions):** tests run on GitHub's ARM runners (free for public repositories; native ARM, no emulation). A release builds each image for `linux/arm64` (production) and `linux/amd64` (the test site, §13.1), each on a native runner, and pushes them to GHCR under **one tag**, the commit SHA; every machine pulls its own variant.
2. **Release: manual, by the owner (ADR-046 and its amendments).** `release.yml` runs on demand, refuses a commit whose CI has not passed, scans the images and pushes them to GHCR. The owner then starts the pull-based agent on the server (`deploy/agent/`), which pulls the new digest, recreates the service, waits for its health check, and rolls back on failure. CI never holds SSH keys to the server: the server pulls, nothing pushes in.
3. **Deploy procedure** (M0-22, one command `vocuc-deploy`; a release is the pair of api and web images from one commit):
   1. `pull` the new images (no downtime).
   2. If the release has migrations: check the free disk space, take a database dump and read it back. No good dump, no migration.
   3. Run migrations as a one-off container (`vocuc migrate`, migrator database role). Migrations must be **backward compatible** (expand → deploy → contract in a later release) so the old version keeps working while the new one starts.
   4. Recreate `api` and `worker`, wait for healthy; then recreate `web`, wait for healthy. Only then is the release recorded as the current one; if a step fails, all services go back to the release before. During the few seconds `next` restarts, nginx serves stale pages from the micro-cache and Cloudflare serves its cached copies.
   5. Warm the home page and top stories; check `/health` endpoints and error rate for 10 minutes.
   6. **Rollback:** `vocuc-deploy --rollback` starts the previous pair of images (kept for 5 releases) and never changes the database. Database rollbacks are avoided by the expand/contract rule.
4. **When:** production: outside Vietnamese peak hours (§10).

## 7. Host tuning **[approval — each item changes the whole machine]**

| Setting | Now | Proposed | Why |
|---|---|---|---|
| Transparent huge pages | `always` | `madvise` (via a `tuned` profile so it survives reboots) | `always` causes latency spikes and memory bloat in PostgreSQL |
| `vm.swappiness` | 60 | 10 | Keep database pages in RAM; swap only under real pressure |
| `vm.overcommit_memory` | 0 | keep 0 | No Redis in v1 (ADR-005), so the Redis-specific recommendation no longer applies |
| `net.core.somaxconn` | 4096 | keep | Already adequate |
| File descriptors | 524288 | keep | Already adequate |

These are low-risk for the other services but still machine-wide, so each needs the owner's approval before applying.

## 8. Isolation on a shared host

The machine also runs AI-agent services, some as root. Anything running as root (and anything in the `docker` group, which is root-equivalent) can read the project's database volume and secrets. Minimum measures:
- `.env` files mode 600 in a directory of mode 700; no secrets in shell history, logs or the repo.
- **Known limit:** today the deploy user is `opc`, which also has passwordless `sudo` and is in the `docker` group, and other agents run as `opc`. Whoever controls `opc` controls the host and can read these files. Rootless containers stop a container escape from landing on root directly, but not this. **Before real user data exists, production needs its own user without `sudo` and without the `docker` group. [owner decision]**
- PostgreSQL reachable only on the project's Docker network; separate DB roles for the API (least privilege) and for migrations.
- Backups encrypted before leaving the machine (§11).
- Do not give agents on this machine standing access to production secrets; the deploy step is run with explicit owner approval.

Longer term, production data should not share a host with experimental agents. If the Oracle account is on the Always Free tier (4 Ampere cores / 24 GB in total), there may be 1 core / 8 GB left for a second small VM — candidates: staging, or moving the agents off the production host. **[owner decision]**

## 9. Monitoring and alerts (light, budget-friendly)

- **Host:** reuse Performance Co-Pilot (`pmlogger` already records CPU, memory, disk, network); add simple alert rules for RAM available < 1.5 GB, disk > 80%, load > 3 for 10 minutes.
- **Services:** Docker health status; `/health` on `api` and `next`; structured JSON logs (rotated as in §5.1).
- **External:** a free uptime monitor checking the home page and one chapter page every minute, from outside Oracle's network.
- **Cloudflare analytics** for cache hit ratio (target ≥ 90%, ARCHITECTURE §6).
- **Alert delivery:** every alert above goes through the `Alerter` port to the owner's Telegram (email as second channel), throttled per alert kind; procedures in `docs/RUNBOOK.md`. Targets: RPO ≤ 1 h, RTO ≤ 4 h (ADR-039).

## 10. Scheduling (server clock is UTC; Vietnam is UTC+7)

| Window (Vietnam) | Window (UTC) | Use |
|---|---|---|
| 20:00–23:00 | 13:00–16:00 | **Peak reading — no deploys, no heavy jobs** |
| 02:00–04:00 | 19:00–21:00 | Backups, deploys, ranking/recommendation batch jobs, `VACUUM ANALYZE` checks |
| Weekly, Sunday 03:00 | Saturday 20:00 | Restore drill check (automated restore of last dump into a temporary container) |

## 11. Backups and recovery

- **Since v0.1.0 (M0-36, owner decision 2026-12-25):** a daily dump, encrypted on the server with a public key, collected by a second machine of the owner. The server cannot delete what was collected. **M0-37** (owner, 2026-12-26) sends the same encrypted file to a private Telegram channel; what that protects against and what not: `work/specs/M0-37.md`. Release 1 adds hourly archives to the same second machine: `work/specs/OP-01.md`, which replaces the points about R2 below.
- **Database:** continuous WAL archiving + daily base backup with WAL-G (S3 API) to **Cloudflare R2** (free tier 10 GB), encrypted; retention 7 daily + 4 weekly. Target RPO ≤ 1 hour initially (SECURITY.md T9), achievable with WAL archiving.
- **Media volume:** not settled. The owner chose the second machine instead of R2, OP-01 leaves the covers out, and no module has the task yet: [RELEASE-1.md](RELEASE-1.md) §6.
- **Configuration:** `compose.yml` comes from the repo; `.env` backed up encrypted to R2 separately.
- **Machine level:** enable Oracle's block-volume backup policy for the boot volume (weekly) as a second, independent copy.
- **Restore drill** before launch and weekly automated restore test (§10). A backup that has not been restored is not a backup.

## 12. Open decisions for the owner

| # | Decision | Recommendation |
|---|---|---|
| 1 | Register a domain for Cloudflare | Required for the CDN; `.vn` or `.com` |
| 2 | ~~Fate of the existing `thuvienvocuc.duckdns.org` site~~ | **Decided 2026-12-22:** it is the production address until the real domain exists (§13) |
| 3 | Memory cap for the agent gateway container | Cap it (e.g. 3 GB) so it cannot crowd out the database |
| 4 | Apply host tuning (§7) | Yes, one item at a time, before the load test |
| 5 | R2 account for backups | Needed before launch |
| 6 | Separate VM for agents or staging (§8) | Check remaining Always Free capacity |
| 7 | ~~Location of the v1 Rust backend~~ | **Resolved 2026-12-19:** in `backend/`; architecture-level audit in `reports/00-backend-audit.md` (PR #6) |

## 13. Environments

**Decided by the owner (2026-12-22): this VPS only runs the product. It is not a test environment.** This replaces the decision of 2026-12-19 that made `thuvienvocuc.duckdns.org` on this VPS the test site.

### 13.1 Which environment does what

| Environment | Where | Used for |
|---|---|---|
| **CI** | GitHub-hosted machines | every automated test, including the real deploy path: rootless install, deploy, broken release with rollback, engine restart |
| **Test site** | a separate Intel machine of the owner, **never this VPS** (decided 2026-12-23): `linux/amd64`, 4 cores, 7 GB of memory, Ubuntu. Its web address is not decided yet | owner review on a real URL, integration runs, the M0-22 rehearsal, load tests L1–L6 |
| **Production** | this VPS | only images released from a `main` commit whose CI passed |

- Wherever the documents and specs say "test site", they mean the separate machine in this table.
- **Load test results only predict this VPS if the test site is similar:** `linux/arm64`, 3 cores, and the container limits of §4. On different hardware, report the numbers but do not turn them into a verdict about this VPS. **The test machine is different** (Intel, 4 cores): it finds errors, wrong results and the point where the system breaks, and M0-24 reports its timings as `NO VERDICT`.
- **Test runs on the test machine stay inside containers**, with memory limits, no published ports, and names that start with `vocuc-test`. The machine also runs other services of the owner; they are never stopped or changed.
- Nothing is started on this VPS "to try it": no second copy of the stack, no load tool, no seeded test data.

### 13.2 How the test site differs from production

| Aspect | Test site | Production (this VPS) |
|---|---|---|
| Domain | chosen with the machine | `thuvienvocuc.duckdns.org` now, a real domain later (§3.1) |
| CDN | none — direct to nginx | none now; Cloudflare (free plan) with the real domain |
| TLS | Let's Encrypt | Let's Encrypt via certbot now; Cloudflare Origin Certificate, SSL Full (strict) later |
| Real client IP | `$remote_addr` directly | `$remote_addr` now; from the Cloudflare header with origin lock later |
| Rate limits | same zones | project zones (§3.2) |
| Search engines | **always blocked**: `X-Robots-Tag: noindex, nofollow` on every response + `robots.txt` disallow all | blocked **until launch**, then indexed |
| Access | HTTP basic auth (credentials in the server's env, never in the repo) | HTTP basic auth **until launch**, then public |
| Data | seeded test data only; **never a copy of production user data** | real data only |
| Compose project / env | `vocuc`, `~/vocuc/prod/.env` (mode 600), its own secrets | `vocuc`, `~/vocuc/prod/.env` (mode 600), its own secrets; a separate user before real user data (§8) |
| Images | built from the same commit and Dockerfiles, `linux/amd64` | `linux/arm64`, which is what CI tests |

### 13.3 Server setup on this VPS
1. ✅ **Certificate renewed (2026-12-19, approved by the owner).** It had expired on 2026-12-18; renewed with certbot (nginx plugin), now valid until 2027-03-19.
2. ✅ **Automatic renewal enabled for every site on the host (2026-12-19, approved by the owner).** The packaged `certbot-renew.timer` was installed but disabled; it is now enabled (runs twice a day, renews any certificate within 30 days of expiry). A deploy hook `/etc/letsencrypt/renewal-hooks/deploy/reload-nginx.sh` reloads nginx after any renewal, because the one certificate using the `webroot` method does not reload nginx by itself. A dry run of all five certificates succeeded.
3. **[approval]** Add `noindex` headers, `robots.txt` and basic auth to the existing `thuvienvocuc` server block until launch; keep the `127.0.0.1:3000` upstream (the project's Next.js port).
4. If the VM's public IP ever changes, update the DuckDNS record (the name currently points to this server).

### 13.4 Resources
The project budget is ≈ 5.4 GB RAM (§4). Production is the only stack on this VPS and uses ports 3000/8080. When the real domain exists, `thuvienvocuc.duckdns.org` redirects (301) to it.
