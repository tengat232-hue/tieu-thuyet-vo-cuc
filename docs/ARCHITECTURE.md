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
| Hosting | Oracle VPS ARM, 3 cores / 12 GB RAM / 100 GB disk |
| Load target | 1,000 concurrent users, read-heavy |
| Architecture qualities | Inheritable (new devs/agents can take over), scalable (grow beyond one VPS), replaceable parts |

## 2. System overview

```
                        ┌──────────────────────── Oracle VPS (Docker Compose) ───────────────────────┐
  Reader/Author ──HTTPS─▶  Caddy (TLS, reverse proxy, static cache)
  Staff/Admin            │     ├──▶ Next.js frontend (SSR/ISR, port 3000)
                         │     ├──▶ Rust API (Axum, stateless, port 8080) ──▶ PostgreSQL 16
                         │     │         │                                      ▲
                         │     │         ├──▶ Redis (cache, rate limit, queues) │
                         │     │         └──▶ Object storage (covers, uploads) │
                         │     └──▶ Backup cron ──▶ off-site storage            │
                         └───────────────────────────────────────────────────────┘
  Future scale-out: CDN in front of Caddy · API replicas behind LB · PG read replica · Meilisearch
```

Key property: **API and frontend are stateless** (sessions in JWT + Redis, files in object storage, data in Postgres). Scaling later = run more copies, not rewrite.

## 3. Frontend architecture

- **Next.js (App Router) + TypeScript + Tailwind.** Server rendering for SEO (story/chapter pages must be indexable), client components only where interactive.
- Rendering strategy per page type:
  - Home / genre / ranking: ISR (regenerate every 60s) — near-static speed, fresh enough.
  - Story detail: ISR 300s + client fetch for user-specific bits (bookmark state).
  - Chapter reader: SSR with HTTP cache headers; chapter text is immutable once published → long cache.
  - Author Studio / Staff / Admin: client-rendered behind auth, no SEO need.
- **Design system first:** tokens extracted from Figma (color, type scale, spacing, radius, shadow) as CSS variables + Tailwind theme; primitive components (Button, Chip, CoverCard, RankingList…) built and tested before pages. Pages compose primitives, never hand-roll styles.
- **Structure:** `app/` routes by role group `(reader) (author) (staff) (admin)`; `components/ui` primitives; `components/domain`; `lib/api` typed client generated from OpenAPI; `lib/auth`.
- i18n-ready: UI strings in one dictionary file (Vietnamese now), no hardcoded strings scattered in components.
- Performance budget: chapter page < 200 KB transferred (text-first), covers WebP resized (3 sizes), fonts subset for Vietnamese.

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
- **Event bus (in-process first):** domain events (`ChapterPublished`, `CommentReported`, `StoryApproved`) consumed by notification/ranking/cache-invalidation handlers. Later replaceable by a real queue (Redis Streams → NATS) behind the same port.
- **Feature flags** in config/DB: monetization, AI moderation, comments, registration open/closed — ship dark, enable when ready.
- **API versioning:** `/api/v1/...`, OpenAPI published at `/api-docs`; breaking changes go to v2, v1 keeps working for old clients (future mobile app).
- **Idempotency + pagination standards:** cursor pagination for lists, idempotency keys on writes that can double-submit.

## 5. Data architecture

PostgreSQL domains (one DB, clear table ownership):
- Identity: users, sessions/refresh tokens, roles, capabilities, role_capabilities
- Catalog: stories, chapters, genres (2-level), tags (free-form), story_tags
- Engagement: comments (incl. paragraph comments), likes, ratings, favorites, reading_progress, follows
- Moderation: reports, moderation_queue, audit_log
- Reserved for later (tables designed now, unused): wallets, coin_transactions, chapter_unlocks, subscriptions — monetization without migration pain.

Redis: ranking sorted sets, hot-story cache, rate limiting, refresh-token denylist, job queue (image resize, notifications).

Object storage: cover images + uploads via S3-compatible port (local volume on VPS now; Cloudflare R2/Oracle Object Storage later, same code).

Search: PostgreSQL full-text (Vietnamese unaccent) first — zero extra RAM. Port defined so Meilisearch can replace it when catalog grows.

## 6. Capacity plan — 1,000 concurrent on 3 cores / 12 GB

Read-heavy math: 1,000 concurrent readers ≈ 50–150 req/s at peak (a chapter read every ~10–30s per user). With ISR/HTTP cache, most reads never reach the API; API sees mainly comments, progress saves, auth.

Container budget (Docker Compose limits):

| Service | CPU | RAM | Notes |
|---|---|---|---|
| Caddy | 0.3 | 256 MB | TLS + proxy + static cache |
| Next.js | 1.0 | 2 GB | SSR/ISR cache on disk |
| Rust API | 0.8 | 512 MB | stateless, pool 20 conns |
| PostgreSQL | 0.6 | 3 GB | shared_buffers ~1.5 GB, indexes on hot paths |
| Redis | 0.2 | 1 GB | cache + rate limit, LRU eviction |
| Backup/misc | 0.1 | 512 MB | cron, log rotation |
| Headroom | — | ~4.7 GB | OS + spikes + future services |

Disk 100 GB: DB text is small (1M chapters ≈ a few GB); covers are the risk → WebP, max 3 sizes, object-storage port lets us move them off-disk later. Backups rotated, shipped off-site.

Load-test pass bar (Phase 5): 1,000 concurrent simulated readers, p95 chapter page < 800 ms, error rate < 0.1%, no container OOM.

## 7. Security

- Argon2 password hashing; JWT access (15 min) + rotating refresh tokens; Secure/HttpOnly cookies behind HTTPS only.
- Rate limits per IP and per account on auth/write endpoints (Redis).
- Input validation at API boundary; output encoding; CSP headers via Caddy.
- Staff/admin: capability checks on every write + audit log; admin actions require re-auth for sensitive ops (role changes, config).
- Secrets only via environment; `.env.example` documents every variable; no secrets in Git.
- Backups: daily DB dump + WAL archiving target RPO ≤ 1h initially (tighten later), restore drill before launch.

## 8. Deployment & operations

- Docker Compose, multi-stage builds (ARM64 images), dev/prod profiles, per-service resource limits from §6.
- Caddy automatic HTTPS (Let's Encrypt), HTTP/2, gzip/brotli, cache headers for static/covers.
- CI on GitHub: build + unit tests + API smoke tests on every PR; merge only when green (per workflow doc).
- Observability: structured JSON logs, health endpoints (`/health` per service), simple uptime + disk/RAM alerts. No heavy monitoring stack eating the budget.
- Config 100% environment-based; same images run local → VPS → future multi-node.

## 9. Scale-out path (future, no rewrite)

1. **More traffic:** add CDN (Cloudflare) in front; raise ISR cache; API replicas ×N behind Caddy/LB (stateless already).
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

Next step after approval: Phase 0 backend audit mapped against this architecture (keep/fix/add/drop per crate and endpoint).

## 11. Replaceability matrix (future-proofing)

Every external system is behind a **port** (Rust trait). The API/domain code only knows the port; adapters implement it. Switching = new adapter + env config, business logic untouched.

| Component | Port | Now | Future options | Switch cost |
|---|---|---|---|---|
| File storage | `StoragePort` (S3 API) | Local volume (S3-compatible shim) | **Cloudflare R2**, Oracle Object Storage, MinIO, AWS S3 | **Config only** — R2 speaks S3 API; change endpoint + keys in env |
| Database | Repository traits per aggregate | PostgreSQL (SQLx) | MySQL, SQLite, Cloudflare D1 | New adapter crate; domain/app/API untouched. SQL is the only rewritten part |
| Cache/queue | `CachePort`, `QueuePort` | Redis | Dragonfly, Upstash, NATS (queue) | Config or small adapter (Redis protocol compatible options) |
| Search | `SearchPort` | Postgres FTS | Meilisearch, Typesense, OpenSearch | New adapter + reindex job |
| Email | `MailerPort` | SMTP stub | Resend, SES, Mailgun | Config/adapter, small |
| Payment | `PaymentPort` | None (flag off) | VN gateways (VNPay/MoMo/ZaloPay), Stripe | New adapter when monetizing |
| AI moderation | `ModerationPort` | Stub/rules | Any LLM API, local model | New adapter |
| Auth providers | `IdentityPort` | Email+password | Google/Facebook OAuth | Additive adapter |

Honest limits:
- **R2: yes, trivially.** R2 is S3-compatible; our storage port targets the S3 API from day 1, so moving covers to R2 = env change + file sync. Zero code change. Same for Oracle Object Storage.
- **Other database: yes, with bounded work.** Repository traits isolate SQL in the adapters crate. Postgres-specific features we use (FTS, JSONB) would need equivalents in a new adapter; domain rules, use-cases, API, and tests above the port stay. Estimate: days, not a rewrite.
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
- **Rate limiting everywhere** (Redis token bucket): per IP + per account + per endpoint class. Indicative limits: auth 10/min/IP; chapter reads 120/min/account (human reading is far slower); comments 10/min; uploads 20/day/author. Over limit → 429 with Retry-After.
- **No bulk endpoints by design:** max page size 50, cursor pagination only, no "export all" API, chapter list returns metadata only (text only per-chapter). Scraping the catalog then requires millions of rate-limited requests.
- **Scrape pattern detection:** sequential chapter fetching at machine speed across many stories → progressive slowdown (delay + stricter limit), then temporary block. Logged for staff review.
- **Upload limits:** request body cap (e.g. 2 MB API, cover image ≤ 5 MB), file type allowlist by content sniffing (not extension), image re-encode to WebP (kills embedded payloads), per-author storage quota.
- **Auth:** Argon2, JWT 15 min + rotating refresh with reuse detection, login throttling + lockout backoff, password reset via signed expiring links.
- **Authorization:** capability check on every write; ownership check on every author resource; staff actions audited (actor/action/target/before-after).
- **Input/output safety:** parameterized SQL only (SQLx), strict DTO validation, chapter/comment HTML sanitized allowlist, CSP + security headers via Caddy, CORS allowlist from env.
- **Media protection:** covers served with cache headers + hotlink protection (referer check at Caddy); future private files via signed expiring URLs from the storage port.
- **Abuse controls:** comment/report queues, new-author first-story moderation, shadow rate limits for flagged accounts, admin kill-switches via feature flags (close registration/comments/uploads instantly).
- **Backups & recovery:** daily dump + WAL to off-site, restore drill pre-launch, soft-delete for stories/chapters/users (30-day recovery window).

### Tier 2 — after launch, when traffic justifies
- Cloudflare in front: WAF rules, bot management, DDoS absorption, Turnstile CAPTCHA on auth/registration.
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
- **Index:** `tsvector` on title + author + tags + synopsis, Vietnamese config + `unaccent` (search "vo cuc" finds "Vô Cực"). GIN index.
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
- v1: "same genre + high hot score" and "readers of this also read" from co-read counts (nightly job). No ML infra on a 12 GB VPS.
- Later: embedding-based similarity behind `RecommendPort` when catalog/traffic justify.
