# Tiểu Thuyết Vô Cực v2 — Architecture Design

Status: DRAFT for owner approval. No code until approved.
Language rule: project artifacts in English; website UI/content in Vietnamese.

## 1. Goals and constraints

| Item | Decision |
|---|---|
| Product | Vietnamese novel reading/publishing platform, free first, monetize later |
| Roles | Reader, Author, Staff (limited, audited), Admin (policy/dashboard) |
| Backend | Reuse existing Rust backend (Axum + Tokio + SQLx), audit before reuse |
| Frontend | Redesign in Figma first; gold/white/sea-blue; phone + laptop |
| Hosting | Shared Oracle VPS ARM: 3 cores / 16 GB RAM (≈ 9.7 GB free, project budget ≈ 6 GB) / 136 GB disk — see [DEPLOYMENT.md](DEPLOYMENT.md) |
| Load target | 1,000 concurrent users, read-heavy |
| Architecture qualities | Inheritable (new devs/agents can take over), scalable (grow beyond one VPS), replaceable parts |

## 2. System overview

```
  Reader/Author ─┐
  Staff/Admin   ─┴─HTTPS─▶ Cloudflare CDN (free: page + asset cache, DDoS, bot filter)
                                   │ cache misses + per-user calls only
             ┌──────────────────── ▼ ── Oracle VPS (Docker Compose) ─────────────────────┐
             │  host nginx, shared with other sites (TLS, proxy, micro-cache, limits)   │
             │     ├──▶ Next.js frontend (ISR page cache, port 3000)                    │
             │     ├──▶ Rust API (Axum, stateless, port 8080) ──▶ PostgreSQL 16         │
             │     │         ├──▶ Redis (cache, rate limits, counters)                  │
             │     │         └──▶ Object storage (covers, uploads)                      │
             │     └──▶ Backup cron ──▶ off-site storage                                │
             └──────────────────────────────────────────────────────────────────────────┘
  Future scale-out: API replicas behind LB · PG read replica · Meilisearch · paid Cloudflare WAF
```

Key property: **the API is stateless** (short-lived JWT access tokens, refresh tokens in Postgres, files in object storage, data in Postgres). The frontend is stateless except for the Next.js ISR page cache, which lives on local disk on one VPS and moves to a shared cache handler (Redis) before a second frontend copy is added (§9). Scaling later = run more copies, not rewrite.

**Where caching happens:** the origin proxy is the **host nginx** that already serves other sites on this machine (Caddy from earlier drafts is dropped — it cannot share ports 80/443, see DEPLOYMENT.md §3). Page caching happens in two main layers: **Cloudflare CDN in front (from day one)** serves cached public pages and assets from its Vietnam locations, and **Next.js ISR** on the VPS serves whatever Cloudflare misses. The capacity plan in §6 depends on both. A third, small layer — an nginx micro-cache (30s, public pages only, serve-stale on errors) — protects against Next.js restarts and request bursts (DEPLOYMENT.md §3.3).

## 3. Frontend architecture

- **Next.js (App Router) + TypeScript + Tailwind.** Server rendering for SEO (story/chapter pages must be indexable), client components only where interactive.
- Rendering strategy per page type:
  - Home / genre / ranking: ISR (regenerate every 60s) — near-static speed, fresh enough.
  - Story detail: ISR 300s + client fetch for user-specific bits (bookmark state).
  - Chapter reader: ISR with **on-demand revalidation only** (no timer). A page is rendered once, served from the ISR cache, and re-rendered only when the API's revalidation webhook fires on chapter publish/edit. Long `Cache-Control` headers so a future CDN can cache it too.
  - Author Studio / Staff / Admin: client-rendered behind auth, no SEO need.
- **Design system first:** tokens extracted from Figma (color, type scale, spacing, radius, shadow) as CSS variables + Tailwind theme; primitive components (Button, Chip, CoverCard, RankingList…) built and tested before pages. Pages compose primitives, never hand-roll styles.
- **Structure:** `app/` routes by role group `(reader) (author) (staff) (admin)`; `components/ui` primitives; `components/domain`; `lib/api` typed client generated from OpenAPI; `lib/auth`.
- i18n-ready: UI strings in one dictionary file (Vietnamese now), no hardcoded strings scattered in components.
- Performance budget: chapter page < 200 KB transferred (text-first); **first-party JS < 50 KB gzipped on top of the Next.js/React runtime** (the App Router always ships its runtime, typically ~80–100 KB gzipped, so a total under 50 KB is not achievable with Next.js); covers pre-generated as WebP in 3 sizes at upload; fonts subset for Vietnamese.

## 4. Backend architecture (Rust, reuse + extend)

Existing workspace shape is kept — it is already inheritable:

```
crates/
  common    config (env-only), errors, logging, ids
  domain    entities + business rules, no I/O
  ports     traits: repositories, storage, cache, mailer, ai-moderation, payment
  adapters  Postgres, Redis, S3-compatible storage, SMTP, (future) payment/AI providers
  app       use-cases orchestrating domain + ports
  api       Axum routes, DTOs, OpenAPI (utoipa), auth middleware
```

Rules that make it inheritable/scalable:
- **Ports & adapters:** every external system sits behind a trait. Swap Postgres→other DB, local disk→S3, stub AI→real provider without touching domain/app code.
- **Capability-based RBAC**, not role hierarchy: permissions like `story.publish`, `chapter.moderate`, `user.ban`, `system.config`. Roles are bundles of capabilities; Admin edits staff bundles. New features add capabilities, not new role checks scattered in code.
- **Audit log as a domain concept:** every staff/admin write records actor, action, target, before/after. Non-negotiable for staff trust.
- **Events via transactional outbox:** domain events (`ChapterPublished`, `CommentReported`, `StoryApproved`) are written to an `outbox` table **in the same database transaction** as the change that caused them. A dispatcher (inside the API process for now) claims rows with `SELECT … FOR UPDATE SKIP LOCKED`, runs the handlers (notification, ranking, cache revalidation) and marks them done. Events survive a crash and are processed once even with several API replicas. Handlers must be idempotent. Later the dispatcher can publish to a real queue (Redis Streams → NATS) behind the same port.
- **Feature flags** in config/DB: monetization, AI moderation, comments, registration open/closed — ship dark, enable when ready.
- **API versioning:** `/api/v1/...`, OpenAPI published at `/api-docs`; breaking changes go to v2, v1 keeps working for old clients (future mobile app).
- **Idempotency + pagination standards:** cursor pagination for lists, idempotency keys on writes that can double-submit.

## 5. Data architecture

PostgreSQL domains (one DB, clear table ownership):
- Identity: users, sessions/refresh tokens (**source of truth for refresh-token rotation and reuse detection**), roles, capabilities, role_capabilities
- Catalog: stories, chapters, chapter_versions, genres (2-level), tags (free-form), story_tags. **Chapter text is versioned:** an edit creates a new version; every paragraph carries a stable ID that survives edits (new paragraphs get new IDs, deleted ones are marked removed), so paragraph comments stay attached.
- Engagement: comments (incl. paragraph comments), likes, ratings, favorites, reading_progress, follows
- Moderation: reports, moderation_queue, audit_log
- Infrastructure: outbox (domain events), jobs (background work such as image resize and notifications — a Postgres queue, so jobs are never evicted)
- Reserved for later (tables designed now, unused): wallets, coin_transactions, chapter_unlocks, subscriptions — monetization without migration pain.

Redis holds **only data we can afford to lose or rebuild**: ranking sorted sets (rebuildable from Postgres), hot-story cache, autocomplete cache, rate-limit counters, shared per-chapter comment counts, and buffered read counts/ranking events (flushed to Postgres every 5 minutes; a crash loses at most a few minutes of view counts, which is acceptable). Eviction policy `volatile-lru`: only keys with an expiry are evicted, and every cache key gets an expiry. No auth or security state and no job queue in Redis — losing a key must never un-revoke a token or drop a job.

Object storage: cover images + uploads via S3-compatible port (local volume on VPS now; Cloudflare R2/Oracle Object Storage later, same code).

Search: PostgreSQL full-text (`simple` config + `unaccent` + `pg_trgm`; Postgres has no built-in Vietnamese config) first — zero extra RAM. Port defined so Meilisearch can replace it when catalog grows.

## 6. Capacity plan — 1,000 concurrent on a shared 3-core / 16 GB VPS

Read-heavy math: 1,000 concurrent readers ≈ 50–150 page req/s at peak (a chapter read every ~10–30s per user). Public pages are cached at Cloudflare; at an indicative 90% hit ratio the VPS sees ~10–20 page req/s, served from the Next.js ISR cache, so most reads never reach the API or Postgres. The API sees mainly comments, progress saves, auth and per-user state. (Origin caching: Next.js ISR plus the nginx micro-cache — see §2.) The hit ratio is an estimate until measured in the Phase 5 load test.

### 6.1 Peak-time rules (the real bottleneck is the single Next.js process, ~1 core)

1. **CDN first.** Public pages (home, genre, ranking, story, chapter, search) and all static assets/covers are cacheable at Cloudflare. Pages that vary per user are never cached at the CDN; per-user data arrives through separate API calls (rule 4).
2. **No automatic link prefetch on lists.** Next.js prefetches every link that scrolls into view by default; a home page with ~50 cover links can trigger ~50 background requests per visitor. Lists prefetch on hover/touch only. The reader keeps exactly one deliberate prefetch: the next chapter at 70% scroll.
3. **New-chapter spike handling.** The real peak is a popular story releasing a chapter and its followers arriving within the same minute. The outbox `ChapterPublished` handler runs in this order: (a) revalidate the chapter, story and home pages; (b) **warm** them by requesting each once so the ISR cache and Cloudflare hold a ready copy; (c) only then send follower notifications, **spread over 1–2 minutes** in batches. Readers never hit an unbuilt page.
4. **One personal request per page, none for guests.** A page needs at most one call for the user's own state (e.g. `me/story/{id}`: shelf, follow, rating, read markers, continue target). Requests without a session cookie skip it entirely — guests are the majority of traffic. Data that is the same for everyone (paragraph comment counts, ratings summary) is a **separate, publicly cacheable** call (Redis 30s + CDN 30s).
5. **Write less.** Reading progress syncs at most once every 60s plus on page hide (≈ 17 writes/s at 1,000 logged-in readers instead of 67). Read counts and ranking events are buffered in Redis and flushed to Postgres in batches every 5 minutes — never one database write per read.
6. **Origin must survive without the CDN.** The load test runs twice: through Cloudflare, and directly against the VPS. Direct-to-origin must still meet the pass bar at a reduced target (indicative 300 concurrent), so a Cloudflare problem degrades the site instead of taking it down.

Container budget (Docker Compose limits; the machine is shared and ≈ 9.7 GB RAM is free — DEPLOYMENT.md §4 is the source of truth):

| Service | CPU | RAM | Notes |
|---|---|---|---|
| nginx (host, shared) | — | — | already running for other sites; not a project container |
| Next.js | 1.0 | 1.5 GB | ISR page cache on a named volume |
| Rust API | 0.7 | 512 MB | stateless, pool 20 conns, outbox dispatcher |
| PostgreSQL | 0.7 | 3 GB | shared_buffers 1 GB, indexes on hot paths, protected from the OOM killer |
| Redis | 0.2 | 512 MB | cache + rate limit, `volatile-lru`, maxmemory 384 MB |
| Backup | 0.1 | 256 MB | scheduled only |
| **Project total** | **2.7** | **≈ 5.8 GB** | ≈ 3.9 GB of the free RAM stays as margin for the other services on the host |

CPU limits total 2.7 of 3 cores; the other services on the host are mostly idle today but outside the project's control, so the Phase 5 load test runs on the real, shared machine.

Disk 136 GB (111 GB free): DB text is small (1M chapters ≈ a few GB); covers are the risk → WebP, max 3 sizes, object-storage port lets us move them off-disk later. Backups rotated, shipped off-site.

Load-test pass bar (Phase 5): 1,000 concurrent simulated readers, p95 chapter page < 800 ms, error rate < 0.1%, no container OOM. The test profile must be realistic: a new-chapter spike (most users opening the same new chapter within 60s of the notification), logged-in readers syncing progress, mobile-network latency, list browsing with hover prefetch, ~10% bot traffic, and the origin-only run from §6.1 rule 6.

## 7. Security

- Argon2 password hashing; JWT access (15 min) + rotating refresh tokens stored in Postgres; Secure/HttpOnly cookies behind HTTPS only.
- **CSRF protection** (auth is cookie-based): cookies set `SameSite=Lax` (refresh cookie `SameSite=Strict`, scoped to the refresh path), and every state-changing request must carry a CSRF token (double-submit) and pass an `Origin` check. GET requests never change state.
- Rate limits per IP and per account on auth/write endpoints (Redis), plus edge limits at Cloudflare and nginx for page traffic (§12).
- Input validation at API boundary; output encoding; CSP headers via nginx.
- Staff/admin: capability checks on every write + audit log; admin actions require re-auth for sensitive ops (role changes, config).
- Secrets only via environment; `.env.example` documents every variable; no secrets in Git.
- Backups: daily DB dump + WAL archiving target RPO ≤ 1h initially (tighten later), restore drill before launch.

## 8. Deployment & operations

- Docker Compose, multi-stage builds (ARM64 images), dev/prod profiles, per-service resource limits from §6.
- Host nginx (shared with other sites) as origin proxy: one server block for the project, Cloudflare Origin Certificate (SSL mode Full strict), HTTP/2, gzip (Cloudflare adds Brotli), cache headers for static/covers, micro-cache with serve-stale. Full design: [DEPLOYMENT.md](DEPLOYMENT.md).
- Images are built for ARM64 in GitHub Actions and pulled by the server; **nothing is compiled on the VPS** (DEPLOYMENT.md §6).
- **Cloudflare (free plan) from launch:** DNS + proxy; cache rules for public HTML pages and assets (respecting origin `Cache-Control`; bypass when a session cookie is present or for `/studio`, `/kiem-duyet`, `/quan-tri`, `/api/v1/me/*`); purge by URL from the outbox handler on publish/edit; Bot Fight Mode on. nginx trusts only Cloudflare's IP ranges for the `CF-Connecting-IP` header, so rate limits see the real reader IP — without this, the host's global per-IP limits would throttle all readers together. Because other sites share ports 80/443 on this host, the origin lock is done in the project's nginx server block (403 for non-Cloudflare connections, switchable for the origin-only test and emergencies), not in the firewall. **Requires a real domain:** DuckDNS subdomains cannot be added to Cloudflare (DEPLOYMENT.md §3.1).
- CI on GitHub: build + unit tests + API smoke tests on every PR; merge only when green (per workflow doc).
- Observability: structured JSON logs, health endpoints (`/health` per service), simple uptime + disk/RAM alerts. No heavy monitoring stack eating the budget.
- Config 100% environment-based; same images run local → VPS → future multi-node.

## 9. Scale-out path (future, no rewrite)

1. **More traffic:** (CDN is already in place from launch) API replicas ×N behind nginx/LB (stateless already; outbox dispatch is replica-safe). Before running a second Next.js copy, switch ISR to a shared cache handler (Redis) so all copies serve and revalidate the same pages.
2. **Bigger catalog:** Meilisearch behind search port; cover storage to R2; PG read replica for read queries.
3. **Monetization:** enable feature flag; wallet/coin tables already designed; payment provider behind port (e.g. local VN gateways).
4. **Mobile app:** same `/api/v1` + OpenAPI contract; push notifications via event bus consumer.
5. **AI features:** moderation/recommendation providers behind ports; stub first, real provider swapped in.
6. **Team growth:** module boundaries + MODULES.md + reports make handover to new devs/agents mechanical.

## 10. Risks and open decisions

| # | Decision | Recommendation |
|---|---|---|
| 1 | Frontend stack confirmation | Next.js (SEO + ISR fit the budget) |
| 2 | Author registration | Open signup, first story moderated (Royal Road model) |
| 3 | Comments | Paragraph comments on from day 1 (differentiator), staff moderation queue |
| 4 | Cover storage start | Local volume via S3 port; move to R2 when disk > 60% |
| 5 | Search start | Postgres FTS; Meilisearch later |
| 6 | Backup target | Off-site (R2/other) — needs owner's account choice |
| 7 | ~~Location of the existing v1 Rust backend~~ | **Resolved 2026-12-19:** in `backend/`. Architecture-level audit: [reports/00-backend-audit.md](../reports/00-backend-audit.md) — verdict: reuse |

Next step after approval: Phase 0 backend audit mapped against this architecture (keep/fix/add/drop per crate and endpoint).

## 11. Replaceability matrix (future-proofing)

Every external system is behind a **port** (Rust trait). The API/domain code only knows the port; adapters implement it. Switching = new adapter + env config, business logic untouched.

| Component | Port | Now | Future options | Switch cost |
|---|---|---|---|---|
| File storage | `StoragePort` (S3 API) | Local volume (S3-compatible shim) | **Cloudflare R2**, Oracle Object Storage, MinIO, AWS S3 | **Config only** — R2 speaks S3 API; change endpoint + keys in env |
| Database | Repository traits per aggregate | PostgreSQL (SQLx) | MySQL, SQLite, Cloudflare D1 | New adapter crate; domain/app/API untouched. All SQL rewritten, plus replacements for Postgres-only features (see below) |
| Cache/queue | `CachePort`, `QueuePort` | Redis | Dragonfly, Upstash, NATS (queue) | Config or small adapter (Redis protocol compatible options) |
| Search | `SearchPort` | Postgres FTS | Meilisearch, Typesense, OpenSearch | New adapter + reindex job |
| Email | `MailerPort` | SMTP stub | Resend, SES, Mailgun | Config/adapter, small |
| Payment | `PaymentPort` | None (flag off) | VN gateways (VNPay/MoMo/ZaloPay), Stripe | New adapter when monetizing |
| AI moderation | `ModerationPort` | Stub/rules | Any LLM API, local model | New adapter |
| Auth providers | `IdentityPort` | Email+password | Google/Facebook OAuth | Additive adapter |

Honest limits:
- **R2: yes, trivially.** R2 is S3-compatible; our storage port targets the S3 API from day 1, so moving covers to R2 = env change + file sync. Zero code change. Same for Oracle Object Storage.
- **Other database: possible, but weeks of work, not days.** Repository traits isolate SQL in the adapters crate, so domain rules, use-cases, API and tests above the port stay. But we deliberately use Postgres-only features — full-text search with `unaccent` and `pg_trgm`, JSONB, `SKIP LOCKED` for the outbox/job queue — and each needs a replacement (search would move to Meilisearch first). Not a rewrite, but not a config change either.
- **Cloudflare D1/Workers: possible but not recommended as primary.** D1 is SQLite over HTTP (higher latency, no real transactions across requests); Workers cannot run our Axum binary natively. Better Cloudflare usage: CDN + R2 + DNS in front of the VPS. The architecture already supports that split.
- Rule for all future code: **no direct calls to external systems outside adapters.** Enforced in module review; a module that bypasses a port fails review.

## 12. Security design (tiered: simple now, hardening later)

### Threats we design against
1. **Bulk scraping** — downloading the whole catalog/chapters to clone the site.
2. **Bulk/abusive upload** — huge files, spam chapters/comments, storage exhaustion.
3. **Account attacks** — credential stuffing, brute force, token theft.
4. **Privilege abuse** — staff exceeding scope, author touching others' stories.
5. **Injection/XSS** — SQL, stored XSS in comments/chapter text.
6. **DoS** — request floods exhausting the small VPS.
7. **Data loss** — disk failure, accidental deletion, ransomware.

### Tier 1 — built into v1 (cheap, high value)
- **Two layers of rate limiting.** Chapter pages are cached and public, so scrapers never touch the API and need no account — API limits alone cannot stop scraping.
  - **Edge (Cloudflare + nginx):** Cloudflare sees every request and applies bot filtering plus its rate-limiting rule; nginx applies per-IP limits (project-specific zones, using the real reader IP) to the requests that reach the origin (cache misses and dynamic calls). Limits are **generous per IP** (indicative 300 page views/min/IP) because Vietnamese mobile carriers put many users behind one shared IP (carrier-grade NAT); a tight per-IP limit would block real readers.
  - **API (Redis token bucket):** per account + per endpoint class, stricter because an account is one person. Indicative: auth 10/min/IP and 5/min/account; comments 10/min/account; uploads 20/day/author. Over limit → 429 with Retry-After.
  - **Search-engine crawlers are allowed** (SEO is a goal): Googlebot/Bingbot are verified by reverse DNS and exempted from scrape limits; anything that only *claims* to be a crawler gets normal limits.
- **No bulk endpoints by design:** max page size 50, cursor pagination only, no "export all" API, chapter list returns metadata only (text only per-chapter). Scraping the catalog then requires millions of rate-limited requests.
- **Scrape pattern detection at the edge:** judged by behaviour, not IP alone — sequential chapter fetching at machine speed across many stories, no assets loaded, no cookies → progressive slowdown (delay + stricter limit), then temporary block. Logged for staff review.
- **Upload limits:** request body cap (e.g. 2 MB API, cover image ≤ 5 MB), file type allowlist by content sniffing (not extension), image re-encode to WebP (kills embedded payloads), per-author storage quota.
- **Auth:** Argon2, JWT 15 min + rotating refresh with reuse detection, login throttling + lockout backoff, password reset via signed expiring links.
- **Authorization:** capability check on every write; ownership check on every author resource; staff actions audited (actor/action/target/before-after).
- **Input/output safety:** parameterized SQL only (SQLx), strict DTO validation, chapter/comment HTML sanitized allowlist, CSP + security headers via nginx, CORS allowlist from env.
- **Media protection:** covers served with cache headers + hotlink protection (referer check at nginx); future private files via signed expiring URLs from the storage port.
- **Abuse controls:** comment/report queues, new-author first-story moderation, shadow rate limits for flagged accounts, admin kill-switches via feature flags (close registration/comments/uploads instantly).
- **Backups & recovery:** daily dump + WAL to off-site, restore drill pre-launch, soft-delete for stories/chapters/users (30-day recovery window).

### Tier 2 — after launch, when traffic justifies
- Paid Cloudflare features on top of the free setup from launch: WAF rules, advanced bot management, more rate-limiting rules; Turnstile CAPTCHA on auth/registration (Turnstile itself is free and can come earlier if signup abuse appears).
- 2FA (TOTP) mandatory for admin, optional for staff/authors.
- Anomaly alerts: traffic spikes, error-rate spikes, mass-report events → notify admin.
- Dependency + container image scanning in CI; automated security updates.
- Content fingerprinting to detect re-uploaded stolen chapters.

### Tier 3 — future scale
- Dedicated WAF/IDS, SIEM-style log analysis, bug-bounty/disclosure policy.
- Per-device session management, risk-based auth (new device/location challenges).
- Watermarking paid chapters when monetization launches.

### Standing rules for every module
- A module that adds an endpoint must declare: auth required?, capability required?, rate-limit class, max payload, audit needed? Missing answers = review fail.
- No endpoint returns unbounded lists. No file upload without size/type/quota checks. No staff/admin write without audit log.

## 13. Search & ranking algorithms

### Search (v1: PostgreSQL, behind SearchPort)
- **Index:** `tsvector` on title + author + tags + synopsis using the `simple` config with `unaccent` (Postgres ships no Vietnamese config; `simple` suits Vietnamese because words are not inflected). Search "vo cuc" finds "Vô Cực". GIN index.
- **Typo tolerance:** `pg_trgm` trigram similarity on title as fallback when FTS returns few results ("kiem ton" ~ "Kiếm Tôn").
- **Ranking of results:** weighted score = text relevance (title > author > tag > synopsis) × popularity boost (log of reads/follows) × freshness (recently updated). Exact-title match always first.
- **Autocomplete:** prefix search on title/author, top 8, cached in Redis, < 50 ms target.
- **Filters/sort:** genre (2-level), tag, status (ongoing/completed), length, sort by relevance / newest update / most read / highest rated. All URL-driven.
- **Upgrade path:** Meilisearch adapter behind same port when catalog > ~50k stories or search latency p95 > 200 ms. No API change.

### Rankings (hot / trending / weekly)
- **Hot score with time decay:** `score = (reads_24h*1 + follows_24h*5 + comments_24h*3 + ratings_24h*4) / (hours_since_update + 2)^1.2`. Rewards active stories, old giants decay unless still read.
- Computed incrementally: engagement events → Redis sorted sets (hourly/daily/weekly windows); API reads top-N, never scans DB per request.
- Anti-gaming: per-account/IP read deduplication (1 counted read per chapter per account per day), staff can pin/exclude stories, new-story boost window (first 7 days) so newcomers are discoverable.
- Admin-configurable weights (dashboard) — policy decision, not code change.

### Recommendations (v1 simple, designed to grow)
- v1: "same genre + high hot score" and "readers of this also read" from co-read counts (nightly job). No ML infra on a shared VPS with a ≈ 6 GB project budget.
- Later: embedding-based similarity behind `RecommendPort` when catalog/traffic justify.
