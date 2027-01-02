# Architecture Decision Record (ADR log)

Status: DRAFT for owner approval. v2 is designed **from scratch**: the v1 backend in `backend/` is reference material only (ADR-022). Each decision lists what was chosen, what was rejected and why, so future developers and agents can change a decision deliberately instead of by accident.

To change a decision: add a new ADR that supersedes the old one; never edit history silently.

| # | Decision | Status |
|---|---|---|
| 001 | Modular monolith: one Rust backend binary + one Next.js app | Proposed |
| 002 | Backend split by business module (vertical slices), not by technical layer | Proposed |
| 003 | Rust + Axum + SQLx + Tokio for the backend | Proposed |
| 004 | Next.js (App Router) + TypeScript + Tailwind for the frontend | Proposed |
| 005 | PostgreSQL is the only data store in v1 — no Redis/Valkey | Proposed |
| 006 | Server-side sessions with opaque cookies, not JWT | Proposed |
| 007 | Same-origin API behind one domain | Proposed |
| 008 | Chapter text stored as a structured block document, never HTML | Proposed |
| 009 | Background work through a transactional job queue in PostgreSQL | Proposed |
| 010 | UUIDv7 internal IDs; human-readable public identifiers | Proposed |
| 011 | Read counting by client beacon, aggregated in memory, deduplicated in batches | Proposed |
| 012 | Rankings and recommendations precomputed by jobs | Proposed |
| 013 | Search with PostgreSQL full-text + trigram behind a search port | Proposed |
| 014 | Media on the local disk behind a storage port, processed by the worker | Proposed |
| 015 | Email through an SMTP port; verified email required to write | Proposed |
| 016 | Abuse protection: Cloudflare + Turnstile + in-process rate limits | Proposed |
| 017 | Monorepo with backend, frontend, deploy, docs | Proposed |
| 018 | OpenAPI generated from the backend is the API contract | Proposed |
| 019 | Capability-based permissions; owner bootstrapped by CLI | Proposed |
| 020 | Store UTC, display Vietnam time | Proposed |
| 021 | Test pyramid with real PostgreSQL, generated contract tests and load tests | Proposed |
| 022 | v1 code is reference only | Proposed |
| 023 | No unused tables; monetization designed but not created | Proposed |
| 024 | Two-factor authentication required for staff and admin from day one | Proposed |
| 025 | Build a smaller first release (MVP) before the full design | Proposed |
| 026 | Walking skeleton with an early load test before module work | Proposed |
| 027 | Redis is a planned future component; v1 code stays Redis-ready | Proposed |
| 028 | Approved "Infinity Orbit" design system replaces the earlier tokens, with accessibility corrections | Accepted (owner, 2026-12-19) |
| 029 | Engineering rules for signature motion | Proposed |
| 030 | Four product roles; owner is a protected admin, not a fifth role | Proposed |
| 031 | Pre-moderation policy is an admin setting (default: untrusted authors) | Accepted (owner, 2026-12-19) |
| 032 | Live control room by polling and in-process presence, no WebSockets in v1 | Proposed |
| 033 | v1 publishes text novels only; comics are a later release | Accepted (owner, 2026-12-19) |
| 034 | Agent hand-off protocol: AGENTS.md, work board, self-contained specs, evidence-based Definition of Done | Accepted (owner, 2026-12-19) |
| 035 | Contract-first integration: four channels, enforced dependency graph, facades, versioned events, schema per module | Accepted (owner, 2026-12-19) |
| 036 | Phone verification before posting (Decree 147/2024): **deferred** until the owner forms a company; extension point kept | Deferred (owner, 2026-12-19) |
| 037 | `just` command contract, local dev stack, pinned toolchains, PostgreSQL 18 | Proposed |
| 038 | CI workflows, required checks, branch protection, dependency updates | Proposed |
| 039 | Alerts via `Alerter` port (Telegram), runbook, RPO 1 h / RTO 4 h | Accepted (owner, 2026-12-19) |
| 040 | Browser and device support matrix incl. Zalo/Facebook in-app browsers; WCAG 2.2 AA | Proposed |
| 041 | SEO and link sharing: canonical, Open Graph, JSON-LD, pre-generated OG images | Proposed |
| 042 | No third-party trackers; first-party product analytics | Proposed |
| 043 | Release 1 organised in epics, split into modules just in time after IC-3 | Proposed |
| 044 | Algorithms and data structures chosen by cost on this machine (ALGORITHMS.md) | Accepted (owner, 2026-12-20) |
| 045 | Media for every format (novel imports, illustrations, manga, comics, webtoons): one content model, direct-to-storage uploads, R2 + CDN delivery (MEDIA.md) | Accepted (owner, 2026-12-20) |
| 046 | Continuous deployment of every merge to `main` to the test site by a server-side pull agent (amended: manual, rootless, and this VPS is production only) | Accepted (owner, 2026-12-20; amended 2026-12-22) |
| 047 | Shared test vectors from a reference generator + mutation testing of changed code (TESTING.md) | Accepted (owner, 2026-12-20) |
| 048 | The chief engineer writes protected acceptance packs; a guard (run from `main`) blocks test loosening; mutation gate; resource budgets as tests | Accepted (owner, 2026-12-20) |

---

## ADR-001 — Modular monolith

**Decision.** One Rust backend binary with three run modes (`serve`, `worker`, `cli`) and one Next.js application. Modules inside the backend have strict boundaries (ADR-002), so a module could later be extracted into a service if ever needed.

**Rejected.** Microservices: each service costs RAM, deploy steps, network hops and failure modes; on a shared 3-core VPS with a ≈ 6 GB budget (DEPLOYMENT.md §4) they are pure overhead. Serverless: cannot run on the VPS and would split data across providers.

**Consequences.** One deploy unit per side; in-process calls between modules; scaling = more copies of the same binary (ARCHITECTURE §9).

## ADR-002 — Vertical modules instead of horizontal layer crates

**Decision.** The backend workspace has one crate per **business module** (`identity`, `catalog`, `library`, `community`, `moderation`, `governance`, `stats`, `discovery`, `notify`, `media`), plus `kernel` (shared types), `platform` (infrastructure and external-system adapters) and `server` (the binary). Inside each module: `domain` (pure rules), `app` (use cases), `infra` (SQL), `http` (routes and DTOs), `jobs`.

**Rejected.** v1's horizontal crates (`domain`, `ports`, `adapters`, `app`, `api`): one feature touches five crates, which made the "≤ 3 files per module" rule impossible and spreads ownership thin.

**Consequences.** A feature lives in one crate, so a micro-module fits in ≤ 6 files (WORKFLOW §3). Modules talk to each other only through another module's public `app` functions or through jobs (ADR-009) — never through another module's tables. Ports & adapters remain for **external systems** (storage, mail, captcha, AI moderation, search engine).

## ADR-003 — Rust, Axum, SQLx, Tokio

**Decision.** Rust stable (2024 edition), Axum 0.8, SQLx 0.8 with compile-time checked queries (offline `.sqlx` data committed for CI), Tokio.

**Rejected.** Node.js (higher RAM per request and a second runtime next to Next.js on 1–2 cores), Go (good fit too, but Rust gives lower memory and the team already has Rust experience from v1).

**Consequences.** API fits in 512 MB; slower compile times are handled by building in CI, never on the server (DEPLOYMENT.md §6).

## ADR-004 — Next.js App Router

**Decision.** Next.js (App Router) + TypeScript (strict) + Tailwind CSS 4, React 19, Node.js LTS. Exact versions pinned at the start of Phase 4 to the latest stable releases.

**Rejected.** Astro (best zero-JS reader, but Studio/Staff/Admin are app-like and would need a second framework); SvelteKit (smaller ecosystem and fewer agent-friendly examples).

**Consequences.** The React runtime is always shipped (the reader JS budget counts first-party code on top of it — FRONTEND-PLAN §9); Cloudflare + ISR keep Node.js CPU low.

## ADR-005 — PostgreSQL only, no Redis in v1

**Decision.** PostgreSQL (current major release, pinned) holds all data, the job queue, search indexes and precomputed rankings. Rate limits, short-lived caches and read counters live **in the API process** (there is exactly one API instance in v1).

**Rejected.** Redis/Valkey from day one: saves nothing at one instance, costs ≈ 0.5 GB RAM, one more service to secure, back up and monitor, and it tempted earlier drafts to store security data in an evicting cache.

**Revisit when** a second API instance is added or the in-process approach shows measurable problems → add Redis (or Valkey) behind the existing `platform` interfaces. No module code changes. The plan, triggers and the rules that keep this cheap are in **ADR-027**.

**Consequences.** Restarting the API loses at most one minute of uncommitted read counts and resets rate-limit buckets — both acceptable.

## ADR-006 — Server-side sessions

**Decision.** Login creates a random 256-bit token; the cookie `__Host-vc_session` (HttpOnly, Secure, SameSite=Lax, Path=/) carries it; PostgreSQL stores only its SHA-256 hash with expiry (30 days idle, 90 days absolute). Lookups are cached in-process for 30 seconds. Logout, password change, ban and "log out other devices" delete rows and evict the cache immediately. A non-secret cookie `vc_li=1` tells frontend JavaScript that a session exists (the real cookie is invisible to JS).

**Rejected.** JWT access + refresh tokens: needs rotation, reuse detection and a denylist to revoke — more moving parts than a session table, and the stateless benefit is irrelevant with one API instance. A session lookup is one primary-key query (cached).

**Consequences.** Instant revocation; simpler auth code; CSRF protection required because auth is cookie-based (ADR-016, SECURITY.md §4).

## ADR-007 — Same-origin API

**Decision.** The browser talks to `https://<domain>/api/v1/...`; nginx routes `/api/` to the API and everything else to Next.js. Next.js server code calls the API over the internal Docker network.

**Rejected.** A separate `api.` subdomain: needs CORS, complicates cookies and doubles TLS/CDN configuration.

**Consequences.** No CORS in production; cookies are first-party; one Cloudflare zone.

## ADR-008 — Structured chapter content

**Decision.** A chapter revision is a JSON document: an ordered list of blocks `{id, type, text, marks}` with types `paragraph`, `heading`, `quote`, `scene_break` and inline marks `bold`, `italic`. Every block has a stable short `id` that survives edits. The server validates the schema; Next.js renders blocks to HTML on the server. Comments are plain text.

**Rejected.** Storing sanitized HTML: needs a sanitizer forever, paragraph identity is fragile, and every rendering path must stay safe.

**Consequences.** Stored XSS is impossible by construction for chapter text and comments; paragraph comments stay attached across edits; the editor (Tiptap) is restricted to this schema.

## ADR-009 — Transactional job queue in PostgreSQL

**Decision.** A `jobs` table; use cases insert jobs **in the same transaction** as the change that causes them (this is the outbox). A separate `worker` container (same image, `worker` mode) claims jobs with `FOR UPDATE SKIP LOCKED`, retries with backoff, and runs a small scheduler for periodic jobs. Handlers are idempotent.

**Rejected.** Redis queues (ADR-005), external brokers (NATS, RabbitMQ — another service), in-process events (lost on crash).

**Consequences.** No lost events; works with several API/worker copies; queue depth visible with SQL.

## ADR-010 — Identifiers

**Decision.** UUIDv7 (time-ordered, index-friendly) primary keys. Public identifiers: story `slug` (old slugs redirect), chapter `number` within a story (immutable once published), user `handle`. Internal UUIDs appear only in authenticated APIs (Studio, Staff, Admin).

**Consequences.** Clean Vietnamese URLs (`/truyen/kiem-ton-vo-cuc/chuong-58`) and stable links.

## ADR-011 — Read counting

**Decision.** The reader page sends a beacon (`POST /api/v1/reads`) when a chapter counts as read (80% scrolled or 30 s per 1,000 words — 04-READER §4). The API aggregates in memory and every 60 s writes one batch: dedupe keys into a day-partitioned table with `ON CONFLICT DO NOTHING`, counting only new rows into daily stats.

**Rejected.** One database write per page view (v1); counting on page render (pages are cached, so the server never sees most views).

**Consequences.** Correct counts with cached pages; dedupe per account, or per device cookie + IP prefix for guests; at most one minute of counts at risk on a crash.

**Amendment (2026-12-23, owner, #122).** The rule above (80% scrolled **or** the time) stands for M0. In Release 1, together with public rankings, a read counts only after 80% scroll **and** a minimum reading time (ALGORITHMS §6).

## ADR-012 — Precomputed rankings and recommendations

**Decision.** The worker recomputes rankings (hot, weekly, monthly, top-rated, new) every 10 minutes into `ranking_snapshots`, and "readers also read" recommendations nightly. Pages read snapshots; nothing is computed per request.

**Consequences.** Constant-time ranking reads; admin weight changes apply at the next run (preview available).

## ADR-013 — Search

**Decision.** PostgreSQL full-text search (`simple` configuration + `unaccent`) on a generated column, plus `pg_trgm` similarity for typos, behind a `SearchIndex` port.

**Amendment (2026-12-22, #122).** The document is **written by the catalog application**, not by a generated column: generated columns cannot read other tables, and `unaccent` is not immutable (ALGORITHMS §7).

**Revisit when** the catalog passes ~50,000 stories or search p95 exceeds 200 ms → Meilisearch adapter.

## ADR-014 — Media

**Decision.** Uploads go to a local disk directory behind an S3-style `ObjectStore` port. The worker re-encodes images with libvips into WebP in 3 sizes and strips metadata. The API's static-file handler serves `/media/` with immutable cache headers; nginx and Cloudflare cache it (host nginx cannot read container volumes under SELinux without a custom policy — DEPLOYMENT.md §2).

**Revisit when** disk use passes 60% → Cloudflare R2 adapter (configuration change).

## ADR-015 — Email

**Decision.** An SMTP `Mailer` port (any transactional provider). Verified email is required to comment, rate, report or publish. Emails: verification, password reset, optional new-chapter digest.

## ADR-016 — Abuse protection

**Decision.** Cloudflare in front (production), Cloudflare Turnstile (free) on registration, password reset and login after repeated failures, in-process rate limits per IP and per account (GCRA algorithm), CSRF tokens on every state-changing request. Details in SECURITY.md.

## ADR-017 — Monorepo

**Decision.** One repository: `backend/` (Rust workspace), `frontend/` (Next.js, pnpm), `deploy/` (Compose, nginx template, env example), `docs/`, `reports/`, `work/` (board and specs, ADR-034), `AGENTS.md`. CI on GitHub Actions with native ARM runners.

## ADR-018 — API contract

**Decision.** The backend generates OpenAPI from code (utoipa); the generated `openapi.json` is committed; the frontend generates TypeScript types from it (openapi-typescript). CI fails if the committed contract and the code differ, and runs generated contract tests (Schemathesis) against it.

**Amended (2026-12-26, #308).** Schemathesis was never set up. Release 1 does without it: the access table test of PL-02 calls every route in every role, and each pack tests wrong input for its own routes.

**Consequences.** One source of truth; frontend and backend cannot silently disagree.

## ADR-019 — Capability-based permissions

**Decision.** Permissions are capabilities (`story.review`, `comment.hide.any`, ...). Roles are bundles of capabilities stored in the database; system roles are seeded; admins edit bundles (except the owner role). The first owner is created by a CLI command on the server — **registration never grants privileges**. Full list in DOMAIN.md §4.

**Rejected.** A fixed role ladder (v1 "mod+"): every new feature needs code changes to permission checks.

## ADR-020 — Time

**Decision.** All timestamps are `timestamptz` in UTC; the server clock stays UTC; the UI shows Asia/Ho_Chi_Minh; scheduled publishing is entered in Vietnam time and stored in UTC.

## ADR-021 — Testing

**Decision.** Unit tests for domain rules; integration tests for use cases against a real PostgreSQL (one database per test from a template); HTTP contract tests generated from OpenAPI; Playwright end-to-end tests for the main flows; k6 load tests for the 1,000-user target. Details in WORKFLOW §5.

## ADR-022 — v1 code is reference only

**Decision.** v2 follows these documents, not v1. When a module is built, v1 code may be copied **only** where it already matches the module spec (candidates: Argon2 hashing, error envelope, Vietnamese genre seed data). The architecture-level review of v1 is in `reports/00-backend-audit.md`.

**Amended (owner, 2026-12-26).** `legacy/v1-backend` is deleted: it was never built or deployed, and its old lock files caused 10 of 15 security alerts. All 66 files stay in Git under the tag `v1-backend-final`.

## ADR-023 — No unused tables

**Decision.** Only tables that v1 features use are created. Monetization (wallets, coins, chapter unlocks, subscriptions) is designed in DOMAIN.md §6 and created by migration when the feature is built, behind a feature flag.

**Rejected.** Creating empty future tables now: they rot, mislead and still need migrations later.

## ADR-024 — Two-factor authentication for staff

**Decision.** TOTP two-factor authentication is mandatory for any account holding a staff or admin capability, optional for authors and readers. Sensitive admin actions also require re-authentication within the last 10 minutes.

**Consequences.** A stolen staff password alone cannot moderate, ban or change permissions.

## ADR-025 — MVP first

**Decision.** Release 1 contains only the features listed in ROADMAP.md §3: a safe, complete reading and publishing site (accounts, reading, bookshelf, paragraph comments, ratings, follows, search, basic rankings, Studio, moderation queue, audit log). Recommendations, email digests, scheduled publishing, volumes, comment likes, written reviews and advanced admin screens follow in Release 2+.

**Rejected.** Building the whole design before launch: ~70 endpoints of micro-modules before any reader feedback.

**Consequences.** The architecture is unchanged — deferred features already have their place in the module structure, schema and API, so adding them later needs no redesign. Tables for deferred features are created when those features are built (ADR-023).

## ADR-026 — Walking skeleton and early load test

**Decision.** Before Phase 4 module work, build milestone M0 (ROADMAP.md §2): one story page and one chapter page going through nginx → Next.js → API → PostgreSQL, the job queue and the read beacon, deployed on the test site with the real Compose limits, and load-tested from outside the server. Results are reported in `reports/M0-walking-skeleton.md` and reviewed by the owner.

**Rejected.** Load testing only in Phase 5: capacity estimates (cache hit ratio, Next.js throughput, memory fit on the shared host) would be validated after most of the system is built.

**Consequences.** Wrong estimates surface in the first weeks while they are cheap to fix; the skeleton code is kept as the base for later modules. M0 screens are unstyled and behind basic auth — an explicit, limited exception to "design before code".

## ADR-027 — Future Redis

**Decision.** Redis is a **planned** component, not a rejected one. v1 runs without it (ADR-005); from the first line of code, every use that Redis would later take over goes through a `platform` interface, so adding it is one adapter plus configuration. Owner preference recorded on 2026-12-19: Redis will be added in the future.

**Triggers** (any one): a second `api` instance; a second `next` instance (shared page cache); measured problems with in-process caches or limits (memory pressure, hit ratio, restart effects); real-time features that need fan-out (live notifications, presence).

**What moves to Redis**

| Use | v1 (in-process) | With Redis |
|---|---|---|
| Rate limits | `RateLimitStore` in memory | shared token buckets across instances |
| Session-lookup cache | `Cache` 30 s in memory | shared cache; eviction on logout/ban reaches every instance |
| Other short caches (settings, flags, genres, comment counts, suggestions) | `Cache` in memory | shared cache |
| Read counters before flush | `CounterStore` in memory | `INCR`/HyperLogLog, flushed by the worker |
| Live ranking lists | snapshots every 10 min | sorted sets updated from events; snapshots remain the fallback |
| Cache invalidation between instances | not needed (one instance) | `PubSub` channel |
| Next.js page cache | local disk | shared cache handler |

**What never moves to Redis:** accounts, sessions (source of truth), the job queue, audit log, any data that cannot be rebuilt. Redis holds only data that is safe to lose; losing it must never un-revoke a session or drop a job.

**Rules from day one (checked in review)**
1. No module keeps its own in-memory map as a cache or counter — only `Cache`, `RateLimitStore`, `CounterStore` and `PubSub` from `platform`.
2. Every cache entry has a TTL; cached values are serializable (serde) so they can cross a network.
3. Key naming: `vc:<module>:<entity>:<id>[:<variant>]` (e.g. `vc:catalog:genre-tree`, `vc:identity:session:<hash>`), versioned with a suffix when the format changes.
4. Code must work when the cache is empty or unavailable (fall back to the database), so Redis can restart without an outage.
5. Tests run the same suite against the in-memory adapters and, once added, the Redis adapters.

**Product choice when it is added.** Redis 8 (AGPL option, fine for running it unmodified as a separate server) or Valkey (BSD-licensed fork, protocol-compatible). The adapter speaks the protocol, so the choice can be made then; the decision will be a new ADR.

**Deployment when added.** One container on the project network, no published ports, `maxmemory` 256–512 MB with `volatile-lru`, persistence off (contents are rebuildable), password from env. Fits the memory margin on the shared host (DEPLOYMENT §4: ≈ 4.3 GB left).

## ADR-028 — Infinity Orbit design system

**Decision.** The owner-approved direction in `docs/DESIGN-DIRECTION.md` and `prototypes/` is the visual reference for production; it supersedes the palette and typography of `docs/frontend/01-TOKENS.md`. Accessibility corrections apply (report 01 §3): text gold on paper `#785C17`, muted text `#6A655A`, `#8A6D1F` only for large text, `#B98A2E` decoration only. Fonts are self-hosted with Vietnamese subsets. The display serif must include a `vietnamese` subset — Instrument Serif does not, so it is replaced by **Noto Serif Display** (regular + italic, Vietnamese subset; decided by owner 2026-12-19).

**Consequences.** Production components re-implement the prototypes' ideas with the design tokens; prototype files stay as references, never as production code.

## ADR-029 — Motion engineering rules

**Decision.** Signature motion (orbit hero, story thread, infinity-thread rail, constellation, living shelf, writing desk, control room) is built as isolated, lazily loaded client components following: transform/opacity only; loops pause off-screen (IntersectionObserver) and on hidden tabs (`visibilitychange`); `prefers-reduced-motion` turns off orbit, grain and travelling lights; grain is a static or ≤ 12 fps stepped texture; `backdrop-filter` only on small fixed bars; no layout reads inside animation frames; each effect has a frame-time check in Playwright (no frame over 50 ms on a throttled mid-range profile).

**Consequences.** The approved motion quality is kept without breaking the chapter-page JS budget or mid-range phones.

## ADR-030 — Four product roles

**Decision.** Product roles: `reader`, `author`, `staff`, `admin` (REQUIREMENTS §2). Staff power comes from capability bundles granted by admins (seeded: `staff-moderation`, `staff-support`). The project owner is an `admin` with `is_owner = true`: created only by CLI, cannot be demoted, sanctioned or deleted through the UI, and is required for `owner.transfer`. Supersedes the five-role table in earlier drafts of DOMAIN.md.

## ADR-031 — Pre-moderation as a setting

**Decision.** Admin setting `moderation.prereview`: `untrusted` (default — stories and chapters from authors without an approved story wait for review), `all` (every new story and chapter), `none` (post-moderation only: reports, AI pre-screen flag). Rejection returns content to the author with a reason.

**Rejected.** Hard-coding "review every chapter": delays every publish, breaks one-action publishing and the new-chapter spike flow (ARCHITECTURE §6.1).

**Default confirmed:** `untrusted` (decided by owner 2026-12-19).

## ADR-032 — Live control room without WebSockets

**Decision.** "Readers online" = distinct viewer keys that sent a read beacon or a light heartbeat (every 60 s while a chapter is visible) in the last 5 minutes, counted in-process through `CounterStore`. KPIs, the 24-hour chart, the moderation count and the activity feed (built from audit and domain events) are fetched by the control room every 15 seconds.

**Changed 2027-01-02 (ST-02).** Only the heartbeat counts. The device cookie of `/reads` has the path of `/reads` and never reaches `/presence`, so a guest who sends both would be counted twice. A reader on a chapter sends the heartbeat anyway.

**Rejected for v1.** WebSockets/SSE: long-lived connections, proxy configuration on the shared nginx and more failure modes for a screen used by a handful of staff.

**Revisit** with Redis (ADR-027): `PubSub` enables server-sent events when live features multiply.

## ADR-033 — Text novels only in v1

**Decision.** v1 publishes text novels. Comics (image-based chapters) are a later release that requires Cloudflare R2 storage, the CDN, an image chapter reader and an upload pipeline for page sets. The chapter block format can add an `image` block type then without changing existing chapters.

**Why.** One comic chapter is roughly 5–15 MB of images; the 136 GB shared disk and an origin without CDN cannot carry that, and the approved screens are text-reader designs.

**Confirmed:** comics come after launch (decided by owner 2026-12-19).

## ADR-034 — Agent hand-off protocol

**Problem.** Any AI agent must be able to clone the repository, know the project state, take one small module, finish it and report — without spending tokens on finished work, and without ever reporting unverified work as done.

**Decision.**
1. **One entry point:** `AGENTS.md` (read by most agent tools; `CLAUDE.md` imports it). It defines the five-step session, the context budget, claiming, the Definition of Done and reporting.
2. **State lives in small files, split by audience:** `work/BOARD.md` holds only open modules (read every session); `work/DONE.md` is the archive (not read); finished modules disappear from the board in the PR that completes them.
3. **Self-contained specs:** each `work/specs/<ID>.md` carries a minimal Context pack (named doc sections, target < 15 KB) and the exact interfaces of its dependencies, copied from their reports. The executor never opens finished code.
4. **Interface sections as the hand-off contract:** every report ends with what the module provides; specs of later modules copy from there.
5. **Atomic claims without shared-file edits:** a unique claim commit pushed to a new remote branch `module/<id>-*`; a rejected push means the module is taken. No lock files, no races on the board.
6. **Evidence-based Definition of Done** (AGENTS.md §5): tests seen failing first, criteria mapped to tests, real PostgreSQL, full regression, static and contract checks, run for real (images, local stack, UI screenshots and axe), scope diff, green CI. Then a fresh-context verifier re-runs the report before the owner merges; merge = done.

**Rejected.** A single growing `MODULES.md` with details of every module (every agent pays for finished work); agents self-declaring PASS (no independent check); lock files committed to `main` (race conditions, noise).

**Consequences.** Coordinators spend effort writing good specs; executors stay focused and cheap. The board and DONE list must be kept accurate — the verifier checks the two lines a PR changes.

## ADR-035 — Contract-first integration

**Problem.** Modules are built by different agents that never read each other's code (ADR-034). Without written contracts, each side guesses the other's interface and integration breaks late.

**Decision.** `docs/INTEGRATION.md` is the contract layer, written and approved before the modules on either side are built.
1. **Exactly four connection channels:** facade calls, domain events via the outbox, the HTTP API, and ports.
2. **One authoritative dependency graph,** enforced by Cargo (no cycles possible) and a CI architecture test. It adds a top-layer `console` module for the control room.
3. **Facade conventions.** The caller's connection or transaction is passed in, so facades never commit. Facades use their own DTOs, re-check capabilities, and change additively only.
4. **Events are past-tense facts** emitted in the same transaction, fanned out per subscriber, delivered at least once to idempotent handlers. They are versioned with `.vN` and checked against golden JSON files.
5. **One PostgreSQL schema per module,** with a CI check that each module's SQL touches only its own schema.
6. **Cross-side contracts** are checked in CI: generated OpenAPI and TypeScript client, the error-code dictionary, and id-based cache tags.
7. **Integration checkpoints** (IC-n) are their own board modules, proving real multi-module flows end to end.
8. **Contract changes** go through `contract` PRs; breaking changes follow expand → migrate → contract.

**Resolved inconsistencies.**
- Story counters are written through a catalog command.
- The search query lives in catalog.
- Notify reads followers through the community facade.
- Cache tags use ids instead of slugs.
- Studio statistics are served by stats.

**Rejected.** Shared database access across modules (hidden coupling). Mock-based contract testing between modules: in a monolith the real provider is cheap to run. Synchronous calls for side effects (couples availability and ordering).

## ADR-036 — Phone verification before posting

**Context.** Decree 147/2024/ND-CP requires social-network accounts to be authenticated with a Vietnamese mobile number before posting or commenting (report 02 G1). This replaces SECURITY §8 "no phone numbers".

**Decision.**
- **Reading never requires an account or a phone number.**
- **Posting capabilities** (comment, rating, report, author profile, publish) require `phone_verified` while the setting `identity.posting_requires_phone` is on. It is on by default in production and off on the test site.
- **Verification:** SMS one-time code through a new `SmsSender` port, with strict anti-pumping limits, one active account per number.
- **Storage:** the number is encrypted at rest, with a hash used for uniqueness.
- **Reserved behind flags, pending legal advice:** an ID-number fallback, optional full name and birth date, and a flow for minors.
- ~~Launch gate: a lawyer confirms the licensing and data obligations before public launch.~~

**Status — deferred (owner decision 2026-12-19).** The owner accepts the risk for now and will add phone verification and any licensing when the project becomes a company. Release 1 does **not** build phone verification, the `SmsSender` port or the phone tables, and posting needs only a verified email. What stays so it can be added later without redesign: posting capabilities are checked in one place (`identity` capability evaluation), so one more requirement (`phone_verified`) can be added there behind the setting `identity.posting_requires_phone`; the design above remains the plan.

## ADR-037 — Command contract and developer environment

**Decision.**
- **A root `justfile` is the single command contract** for agents and CI: `setup`, `up`, `down`, `db-reset`, `test` (whole repository), `check` (all static, drift and architecture checks), `e2e`, `seed-test-data`.
- **Local stack:** `compose.dev.yml` with PostgreSQL 18, api, worker, next, Mailpit and a log-only SMS adapter.
- **Pinned toolchains:** `rust-toolchain.toml`, `.node-version` (active LTS), pnpm via `packageManager`, PostgreSQL 18 everywhere. Upgrades go one PR at a time.
- **Recipes grow with the code:** a module that adds a component extends the recipes in the same PR.

## ADR-038 — CI and repository governance

**Decision.**
- **`ci.yml` on every PR** with jobs `check`, `test-backend` (PostgreSQL 18 service), `test-frontend`, `e2e` (path-filtered) and `build-images` (arm64, no push).
- **`release.yml`** pushes SHA-tagged images to GHCR on merge.
- **Dependabot** sends weekly grouped updates.
- **Branch protection on `main`** (PR required, required checks, up to date, no force-push) is enabled with owner approval once the first CI job exists (M0-02). The current list of required checks is in ADR-048.
- **PR template** contains the Definition-of-Done checklist. CI target: under 15 minutes.

**Amendment (2026-12-23, #190): what is really enforced.** "Up to date" is **not** enforced: the branch protection setting is off (`strict: false`). Checks belong to a commit and do not run again when `main` changes. Instead, every push to `main` runs the guard again for the open pull requests from module branches.
- **It catches** a pull request whose own acceptance pack changed on `main`. The guard turns red until the branch merges `main`, installs the pack and passes CI again. Pull requests with an unchanged pack stay green.
- **It does not catch** two changes that pass alone and break together, or a change on `main` to anything but the module's own pack (another module's pack, `ci.yml`, a spec). If that ever breaks `main`, the owner turns on "Require branches to be up to date before merging".
- **There is a gap of about a minute** between the push to `main` and the new result. After merging a pack, wait for the `guard` run on `main` before the next merge. If that run is red, a pull request may still show an old result: re-run it first.

## ADR-039 — Alerts, runbook and recovery targets

**Decision.**
- **New `Alerter` port:** Telegram bot adapter first, email second. Throttled to one message per alert kind per 30 minutes.
- **Alert sources:** host checks, the uptime monitor, application error rate and p95, dead-letter jobs, backup failures, certificate expiry and disk usage.
- **`docs/RUNBOOK.md`** is written in epic E15.
- **Targets:** RPO ≤ 1 h; RTO ≤ 4 h for a full rebuild and ≤ 15 min for a bad release. Proven by the pre-launch restore drill.

## ADR-040 — Browser and device support

**Decision.**
- **Supported:**
  - iOS Safari 16+;
  - Chrome Android (last 2 versions, including low-end 4 GB phones);
  - desktop Chrome, Edge, Firefox and Safari (last 2 versions);
  - Zalo and Facebook in-app browsers.
- **Playwright profiles:** iPhone 13 WebKit, Pixel 7 Chromium (4× CPU throttle, Fast 3G), laptop 1440 px. In-app browsers are checked on real phones at screen approval.
- **Progressive enhancement only.** Chapter text is readable without JavaScript.
- **Accessibility target:** WCAG 2.2 AA.

## ADR-041 — SEO and link sharing

**Decision.**
- **Every public page has:** canonical URL from config, `hreflang="vi"`, Open Graph/Twitter metadata and JSON-LD (`Book`, `Chapter`, `BreadcrumbList`).
- **OG images:** 1200×630, pre-generated by `media.process` from the cover. No runtime image generation on the 1-core Next.js budget.
- **Redirects:** slug changes answer 301 from slug history.
- **Robots:** `robots.txt` is chosen per environment.
- **Checks:** Playwright assertions per page type.

## ADR-042 — First-party analytics only

**Decision.**
- **No third-party trackers, pixels or ad scripts in v1.**
- **Product metrics come from first-party data** (stats module, control room). Funnels are computed nightly from domain tables.
- **Optional:** cookie-less Cloudflare Web Analytics on production, at the owner's choice.

## ADR-043 — Release 1 epics, split just in time

**Decision.**
- **Release 1 is organised in 16 epics** (board, report 02 G5), ordered by the dependency graph.
- **Splitting:** the coordinator (Claude, as chief engineer) splits each epic into micro-modules and specs after M0 passes IC-3, so lessons from the walking skeleton shape the split.
- **Spec readiness:** specs are written at least one epic ahead of execution, so agents always have `READY` work.

## ADR-044 — Algorithms chosen by cost

**Context.** The project shares a 3-core machine (2.7 CPU budget). Traffic is read-mostly (≥ 10,000 reads per write) and Zipf-distributed.

**Decision.**
- **Every hot-path algorithm is recorded in [ALGORITHMS.md](ALGORITHMS.md)** with its cost on this machine and the threshold for changing it; proofs and parameter estimation are in [ALGORITHMS-MATH.md](ALGORITHMS-MATH.md), and each result has a named property test.
- **Reader requests only read precomputed data**; aggregation, sorting of large sets and external calls run in jobs.
- **Key choices:** NFC + one Rust normaliser for search and slugs; application-written `tsvector`; in-memory autocomplete; exact read dedupe with 16-byte keys; decayed scores for hot ranking, without an hourly table (ALGORITHMS-MATH §3; amended 2026-12-22, #122); Bayesian and Wilson scores; nightly sparse item-to-item recommendations; W-TinyLFU caches with single-flight; GCRA rate limits; lz4 TOAST; narrow counter table; keyset pagination; compress once upstream.
- **Corrections** to DATA-MODEL, BACKEND, M0-03, M0-21 and M0-26 are listed in ALGORITHMS §14.

## ADR-045 — Media for every format

**Context.** Authors want to publish novels, illustrated novels, manga, comics and webtoons. Images cost about 3,600 times more bandwidth per reader than text (MEDIA §3.1).

**Decision.**
- **One content model:** every chapter is a `BlockDocument` mixing paragraph and image blocks; a story has a `format` and a `reading_direction`. Publishing, caching, moderation, rankings and comments stay format-agnostic.
- **Uploads go directly from the browser to storage** through presigned URLs binding size and checksum; one image per request; CBZ archives are unpacked in the browser; multipart only for large files.
- **Images are content-addressed, immutable and served from R2 through Cloudflare**, never from the origin. A real domain, Cloudflare and R2 are therefore hard prerequisites for comics.
- **Release plan:** v1 = novels with DOCX/EPUB/TXT/MD import and author exports (ADR-033 unchanged); v1.1 = illustrated novels; Release 2 = manga, comics, webtoons, offline reading and stolen-image detection.

## ADR-046 — Continuous deployment to the test site

**Context.** The owner wants every merge to `main` deployed to this machine automatically. The server is shared, and the repository is public.

**Decision.**
- **Pull, not push.** `release.yml` builds arm64 images on GitHub, pushes them to GHCR (`:main`, `:sha-<commit>`) with a build-provenance attestation. A systemd timer on the server (`vocuc-test-deploy.timer`, every 60 s) pulls `:main` and deploys a changed digest. GitHub holds no SSH key or server credential.
- **Health-gated with automatic rollback.** The agent pins image digests in `/srv/vocuc-test/state.env`, runs `docker compose up --wait`, and restores the previous digest if the health check fails. A failed digest is not retried.
- **Closed loop.** `release.yml` polls the site's `/version.txt` until it serves the merged commit, so a green run means "live".
- **Trust boundary.** CI can change which image runs. The agent, the compose file and the host configuration change only through `deploy/agent/install.sh` run on the server with the owner's go-ahead.
- **Why not a self-hosted runner:** on a public repository a runner on the server executes workflow code on the host; a pull agent executes nothing from GitHub except container images under fixed limits.
- **Scope.** Test site only. Production keeps a per-release owner go-ahead (gate f) when it exists.
- **Amendment (owner, 2026-12-20): deploys are manual.** Deploying on every merge restarted the site on this small shared machine too often, and the agent polled every minute. `release.yml` now runs only on *Run workflow*. The timer is disabled, and `install.sh` leaves it off unless given `--auto`. The owner deploys with `systemctl start vocuc-test-deploy.service` after a release build. The pull model and its security properties are unchanged.
- **Amendment (owner, 2026-12-22): no root.** The agent and the containers run as the deploy user on a rootless Docker engine, in `~/vocuc`, started with `systemctl --user start vocuc-deploy.service`. This replaces `/srv/vocuc-test`, `/usr/local/bin/vocuc-test-deploy` and the system units named above. The scripts refuse to run as root or on a root engine. See DEPLOYMENT §2 and §8.
- **Amendment (owner, 2026-12-22): this VPS is production only.** It is not a test environment, so "test site" now means a separate machine provided by the owner (DEPLOYMENT §13). The deploy path is tested in GitHub CI on a real rootless engine, and `release.yml` refuses a commit whose CI has not passed. The names change from `vocuc-test` to `vocuc`.
- **Amendment (owner, 2026-12-23): the test site is a separate Intel machine of the owner** (DEPLOYMENT §13.1). From M0-19 on, a release therefore holds an arm64 and an amd64 variant of each image under one tag. Production still runs only arm64.
- **Amendment (2026-12-23, #95): what a release does.** `release.yml` pushes each image without a tag, scans it (a vulnerability of high severity that has a fix stops the release), joins both variants under one digest, attests that digest, and sets the tag `main` last. With a version it also creates the git tag and the GitHub release. The closed loop through `/version.txt` is dropped: the real web image has no such file, and the deploy tool itself waits for health and prints the revision.

## ADR-047 — Test vectors and mutation testing

**Context.** Specs name every test, but a coder still chooses the inputs, and a weak test can pass whatever the code does.

**Decision.**
- **Shared test vectors** (`testdata/vectors/*.json`) fix the critical behaviour by data. A pure-Python reference generator writes them; CI fails if they differ from the generator's output; coders never edit them; a disagreement is reported as `BLOCKED: vector dispute`.
- **Mutation testing in CI** on the PR's changed code only: `cargo-mutants` for Rust, StrykerJS for TypeScript. Critical modules must kill 100% of non-equivalent mutants (each survivor argued equivalent); other product code needs at least 85%; infrastructure modules are exempt.
- **Definition of Done item 11** and the report and verification templates require both.
- **A nightly full mutation run** (Release 1, E1) reports trends without blocking merges.

## ADR-048 — The chief engineer writes the acceptance tests; coders cannot change them

**Context.** Until now each coder wrote the tests for its own module: it set the exam and graded it. The owner has seen coder AIs loosen tests to get a pass. Within one day the same coder also changed a CI workflow that judges its own work (PR #24, outside its file scope). The machine is small, so a module that is merely "correct" but slow or memory-hungry is a defect too.

**Decision.**
1. **Acceptance packs.** For every module, the chief engineer writes the acceptance tests as a pack: `acceptance/packs/<ID>/` holds `pack.json` (destinations, the exact test names, critical flag, exceptions) and the test files. These tests cover every acceptance criterion, the shared vectors, property tests with random seeds, and resource budgets. A module becomes `READY` only when its pack is merged to `main`; before that its status is `TESTS`.
2. **The coder makes them pass and never edits them.**
   - The coder installs the pack (`scripts/acceptance/packs.py install <ID>`), commits it unchanged, shows it failing, then writes the code.
   - It may add its own extra tests.
   - It may not edit, skip or delete an acceptance test, nor any test that already exists on `main`.
3. **CI runs the pack strictly** (job `acceptance`). It copies the pack from `main` over whatever the branch has. It runs the packs of every DONE module plus the branch's own module, with `--include-ignored`. Every test named in `pack.json` must be reported `ok`: missing, ignored, failed or not built all fail the job.
4. **A guard on `workflow_run`** (`guard.yml` + `scripts/acceptance/guard.py`) always runs the rules as they are on `main`, so a PR cannot change the rules that judge it. (`pull_request_target` is blocked by default in public repos since 2026-12-02.) It posts the commit status `test-integrity guard (ADR-048)`, and branch protection accepts it only from the GitHub Actions app. It reads the PR's commits only as data. For `module/*` branches it fails on:
   - changes to protected paths: tests, vectors, CI, specs, docs, the `justfile`, lint, mutation and toolchain configuration;
   - an acceptance file that differs from its pack;
   - an edited or deleted existing test, or a removed test line;
   - escape hatches: `#[ignore]`, `mutants::skip`, `cfg!(test)`, `#[allow]`, `.skip/.only`, `@ts-ignore`, `eslint-disable`, `|| true` in scripts and similar;
   - `[[test]]`, `autotests` or `harness` in `Cargo.toml`, `[lints]` not inherited, or a changed `[workspace.lints]` or `[profile]`;
   - a new `build.rs`;
   - product code that refers to `testdata/` or `acceptance/`.

   The only exceptions are listed per module in its `pack.json` by the chief engineer.
5. **Mutation gate** (`scripts/acceptance/mutation_score.py`). The acceptance tests take part in killing mutants. The required score is 100% for critical modules and for branches that are not module branches, 85% for the rest. An equivalent mutant counts only after the chief engineer adds its exact line to `acceptance/packs/<ID>/equivalent-mutants.txt`.
6. **Resource budgets are tests.** Packs include budget tests that fail on wasted resources:
   - complexity ratios (8× input ⇒ at most 24× time, i.e. linear);
   - SQL query counts per request;
   - response and payload sizes;
   - pool and memory limits.

   These budgets come from ALGORITHMS.md and the specs.
7. **If a pack is wrong**, the coder stops with `BLOCKED: test dispute` and explains why. The chief engineer fixes the pack in a separate PR. Working around the guard is the most serious violation, equal to a false PASS.

**Consequences.**
- Packs are written ahead of the coders, one wave at a time; the board shows `TESTS` until a pack lands. **Amendment (owner, 2026-12-20):** to go faster, a separate **test-author agent** may write a pack by following `docs/TEST-AUTHOR-GUIDE.md`. That agent never implements the same module, and the chief engineer reviews every pack before the owner merges it.
- Coders keep their speed: the pack is the exam and the coder only has to pass it.
- Branch protection on `main` (enabled by the owner, 2026-12-20): every change goes through a PR. The guard, acceptance, backend, docs, vectors and mutation checks must be green, and this applies to admins too. Force pushes and deletion of `main` are blocked.
- **Amendment (owner, 2026-12-23, #173): every job of `ci.yml` is now required, plus the guard, 12 checks in total.** GitHub matches them by exact name, so renaming a job in `ci.yml` needs the same change in the branch protection setting and in this list. Otherwise GitHub waits for the old name and blocks every merge.
  - `test-integrity guard (ADR-048)`
  - `acceptance (chief engineer's tests, ADR-048)`
  - `backend (fmt, clippy, deny, tests)`
  - `docs (links, board vs specs)`
  - `test vectors match the reference generator`
  - `mutation (changed Rust code)`
  - `mutation (changed TypeScript)` (since 2026-12-23)
  - `frontend (lint, typecheck, audit, build, budget, tests)` (since 2026-12-23)
  - `e2e (playwright profiles)` (since 2026-12-23)
  - `script tests (run for real)` (since 2026-12-23)
  - `deploy files (shellcheck, compose, image build)` (since 2026-12-23)
  - `deploy without root (real engine)` (since 2026-12-23)
- **Amendment (2026-12-23, #190, #191): what the guard checks since this date**, besides the list in decision 4.
  - **When:** for each CI run of a pull request, and for all open module pull requests after each push to `main` (ADR-038 amendment).
  - **One commit, several pull requests:** a commit passes only if every open pull request with that head commit passes, forks included. Someone else can therefore turn a commit red by opening a pull request with it; close that pull request and re-run the guard.
  - **Branch names:** a branch that starts with `module` but is not `module/<id>-<name>` in lower case fails, in the guard and in `packs.py`.
  - **The pack:** also the branch's copy of the pack itself (files, suites, test names, `critical`), so packs without installed files count too. Notes and `equivalent-mutants.txt` do not.
  - **Files:** names that git must quote fail. Replacing a test, for example by a symlink, counts as an edit.
  - **Deleted source files:** a coder may move code with its inline tests. Each test name and each assertion of the deleted file must appear in what the branch adds; a new line wrap is fine. Otherwise the chief engineer decides.
  - **Also protected:** the vector link `backend/testdata`; cargo, toolchain, clippy and rustfmt configuration in any directory; `.pnpmfile.*`, `.npmrc`, `pnpm-workspace.yaml`; `frontend/scripts/check-budget.mjs`; `test = false` in a `Cargo.toml`.
  - **`frontend/package.json`:** existing scripts must stay as they are. New ones are allowed, unless they run inside an existing check (`prebuild`, `postinstall`) or replace a tool (`vitest`).
  - **Not closed: forging.** A branch in this repository can carry a workflow with `statuses: write` that posts the guard's status itself; GitHub sees the same app. Forks cannot, their token is read-only. The guard reports every workflow change on a module branch loudly, but a forged status can overwrite its result until the next push to `main`. The complete fix is a separate GitHub App for the guard, with branch protection accepting the status only from that app. That is an **owner decision**.

## ADR-049 — Release 1 in 39 modules, contracts first

- **Status:** proposed 2026-12-24; accepted when the owner merges the Release 1 plan.
- **Decision:** Release 1 is split into the modules of [RELEASE-1.md](RELEASE-1.md). Three contract modules create tables, signatures, routes and API types; features and pages are then built at the same time. This completes the split that ADR-043 announced.
- **Size:** for Release 1 a module may have up to five parts, which is more than WORKFLOW §3 allows. The owner found 133 modules too many.
- **Tests:** an acceptance pack (ADR-048) has at most 8 tests, for the dangerous places. The coder covers the other acceptance criteria with small tests, and the mutation check stays as it is.
- **Changes to earlier decisions** are listed in RELEASE-1 §4, and new algorithms in [ALGORITHMS-R1.md](ALGORITHMS-R1.md). Where these differ from older documents, they win.
- **Change our mind when** two modules in a row do not fit into one session or need more than two rounds of review: then the next ones are split.
