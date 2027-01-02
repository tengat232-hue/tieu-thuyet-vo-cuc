# Backend Design

Status: DRAFT for owner approval. How the Rust backend is organized and how every request, job and module works. Decisions referenced as ADR-xxx are in [DECISIONS.md](DECISIONS.md).

## 1. Workspace layout

```
backend/
├── Cargo.toml              workspace: edition 2024, shared deps, lints (clippy pedantic subset, unsafe forbidden)
├── migrations/             one ordered SQLx directory, files prefixed by module
├── .sqlx/                  offline query metadata (committed; CI builds without a database)
├── openapi.json            generated contract (committed; CI checks for drift)
└── crates/
    ├── kernel/             shared types — no I/O
    ├── platform/           infrastructure + external-system ports and adapters
    ├── modules/
    │   ├── identity/  catalog/  library/  community/  moderation/
    │   └── governance/  stats/  discovery/  notify/  media/
    └── server/             the `vocuc` binary: wiring, router, middleware, CLI
```

### kernel (shared, pure)
IDs (UUIDv7 newtypes per entity), `AppError` + error codes, `Actor` (`Guest` | `User {id, capabilities, verified, mfa_at}`), `Capability` enum, cursor pagination, `Clock` trait, validation helpers (lengths, slugs, Vietnamese-aware normalization), block-document types (ADR-008).

### platform (infrastructure)
| Part | Contents |
|---|---|
| `config` | typed config loaded once from environment variables (§8); fails fast on missing values |
| `db` | connection pools (`api` 10, `worker` 4: ALGORITHMS §2), transaction helper, migration runner |
| `jobs` | `enqueue(tx, Job)` API, `events::emit(tx, &Event)` with fan-out to subscribers (INTEGRATION §6), worker loop (claim with `SKIP LOCKED`, retries with exponential backoff, dead-letter after `max_attempts`), periodic scheduler |
| ports | `ObjectStore`, `Mailer`, `Alerter`, `Captcha`, `ModerationAi`, `SearchIndex`, `RateLimitStore`, `Cache`, `CounterStore`, `PubSub`, `PageRevalidator`, `CdnPurger` |
| adapters | local-disk store, SMTP mailer, Turnstile captcha, stub AI, Postgres search, in-process rate limiter (GCRA), cache, counters and pub/sub (Redis adapters later — ADR-027), Next.js revalidation client, Cloudflare purge client (no-op when not configured) |
| `telemetry` | `tracing` JSON logs, request IDs, optional Prometheus metrics |

Rule: **only `platform` adapters talk to systems outside the database**; modules use the ports.

## 2. Module template

Every module crate has the same shape, so agents can navigate any module the same way:

```
modules/catalog/
├── Cargo.toml
└── src/
    ├── lib.rs          exports only `api` and `module()` (INTEGRATION §4)
    ├── api/            facade functions + DTOs, event payload types (the module's contract, INTEGRATION §5–6)
    ├── domain/         entities, value objects, state machines, invariants (pure, unit-tested)
    ├── app/            use cases: one file per command/query family
    ├── infra/          SQL repositories (SQLx compile-checked queries) for this module's tables only
    ├── http/           Axum handlers, request/response DTOs, OpenAPI annotations
    └── jobs.rs         job handlers owned by this module
```

Rules:
1. `domain` imports only `kernel`. `app` imports `domain`, `kernel`, `platform` ports and other modules' **facades**. `infra` and `http` are private to the module.
2. A module never queries another module's tables (DATA-MODEL ownership, one schema per module). Cross-module reads and atomic commands go through the other module's facade; other side effects go through domain events. Full contract: [INTEGRATION.md](INTEGRATION.md).
3. A use case owns its transaction: it opens it, calls repositories, enqueues jobs, writes audit entries, commits.
4. Handlers stay thin: extract → validate DTO → call one use case → map result.

### A micro-module (WORKFLOW §3) in practice
"`POST /comments`" = `community/src/domain/comment.rs` (rule changes, if any) · `app/create_comment.rs` · `infra/comments.rs` (insert query) · `http/comments.rs` (handler + DTO) · tests. Four files plus tests, one crate.

## 3. Request pipeline

Middleware order in `server` (outermost first):

| # | Layer | Purpose |
|---|---|---|
| 1 | request ID | accept `X-Request-ID` from nginx or generate; attach to tracing span |
| 2 | tracing | structured log per request (method, route template, status, latency, actor id) — never bodies, cookies or tokens |
| 3 | timeout | 10 s default, 30 s uploads |
| 4 | body limit | per route (PL-02, `BODY_CLASSES`) |
| 5 | real client IP | from `X-Real-IP` set by nginx (nginx restores it from `CF-Connecting-IP` behind Cloudflare); the API trusts it only from the nginx address |
| 6 | session | read `__Host-vc_session`, look up (30 s in-process cache), build `Actor`; expired/revoked → guest; suspended/banned → guest + flag. Layers 6 to 8 cover `/api/v1` only. Answers to logged-in requests get `private, no-store` |
| 7 | CSRF | unsafe methods: header token = cookie token, `Origin` in the allowlist |
| 8 | rate limit | class from method and path (`rate_class`, PL-02), keyed by IP and account; the web container has no `read` limit per IP |
| 9 | router | module routes; extractors `RequireSession`, `RequireVerified`, `RequireCap<C>`, `RequireRecentMfa` |

Errors anywhere become the standard envelope with the request ID; `platform::http::error_response` is the only function that builds it. It also logs an internal error once, at `ERROR`, with the request ID and the chain of causes: always the `Display` form, because `Debug` prints refused rows. Panics are caught, logged the same way and returned as `500 internal.error` (M0-06a).

## 4. Authentication details

| Item | Design |
|---|---|
| Password hashing | Argon2id, memory 19 MiB, 2 iterations, parallelism 1 (OWASP baseline); at most 4 hashes at once (semaphore) so login bursts cannot exhaust CPU/RAM |
| Password rules | 8–128 characters; rejected if in a bundled list of the 100,000 most common passwords; no composition rules |
| Login throttling | per account: exponential backoff after 5 failures (up to 15 min); per IP: `auth` class; Turnstile required after 3 failures |
| Sessions | ADR-006; `last_seen_at` updated at most every 5 min; rotation of the token on login and on privilege change |
| 2FA | TOTP (RFC 6238), secret encrypted at rest with a key from env; 10 single-use recovery codes (hashed) |
| Email tokens | 32-byte random, stored hashed, single use |
| Bootstrap | `vocuc admin bootstrap --email <e>` on the server creates the owner (fails if an owner exists) |

## 5. Jobs and schedules

| Job kind | Trigger | Handler (module) | Notes |
|---|---|---|---|
| `chapter.published` | publish / schedule reached | catalog | revalidate story, chapter and its published neighbours, home, genre pages → purge same URLs at Cloudflare → warm them → enqueue `notify.new_chapter` batches spread over 1–2 min |
| `chapter.publish_due` | scheduler, every minute | catalog | publishes chapters whose `scheduled_at` passed |
| `story.changed` | story edit / visibility change | catalog | revalidate + purge story, listing pages |
| `notify.new_chapter` | from `chapter.published` | notify | in-app notifications for a batch of followers (1,000 per job) |
| `notify.email_digest` | scheduler, daily 19:00 UTC (02:00 VN) | notify | optional digest emails |
| `email.send` | various | notify | SMTP with retries |
| `media.process` | upload | media | libvips → WebP s/m/l, strip metadata, delete original |
| `ai.prescreen` | story submit, chapter publish (flag) | moderation | stub now; real provider later |
| `rankings.compute` | scheduler, every 10 min | discovery | hot score (ARCHITECTURE §8) etc. into `ranking_snapshots` |
| `recommendations.compute` | scheduler, nightly | discovery | co-reading from `story_reads` |
| `stats.rollup` | scheduler, every 10 min | stats | update denormalized counters on `stories` |
| `stats.partition` | scheduler, daily | stats | create tomorrow's `read_dedupe` partition, drop old ones |
| `stats.check_counters` | scheduler, daily 20:30 UTC (03:30 VN) | stats | compares the counters of 1% of the stories with a full count, logs a `WARN` for each difference, repairs nothing (CM-02) |
| `purge.soft_deleted` · `sessions.cleanup` · `jobs.cleanup` · `notifications.cleanup` · `media.orphans` | scheduler, daily 20:00 UTC | owners | housekeeping |

Read beacons are **not** jobs: the API aggregates them in memory and flushes every 60 s directly (ADR-011).

Scheduler: runs inside the worker; each periodic job is enqueued with a `dedupe_key` per time slot, so running two workers never doubles work.

## 6. Data access

- SQLx compile-time checked queries, explicit column lists, no `SELECT *`.
- `statement_timeout` 5 s for `vocuc_app` (jobs set their own, longer, per transaction).
- Cursor pagination encodes the sort key + id (opaque base64), stable under inserts.
- Counters are updated by jobs, never in the hot path of a reader request.

## 7. Caching inside the API (ADR-005)

| Cache | TTL | Invalidation |
|---|---|---|
| session lookups | 30 s | evicted on logout/revoke/ban |
| settings + feature flags | 60 s | evicted on admin change |
| genre tree, popular tags | 5 min | evicted on change |
| comment counts per chapter | 30 s | time only (also cached by Cloudflare) |
| search suggestions | 60 s per query prefix | time only |

W-TinyLFU (`moka`), size-weighted, total ≤ 64 MB; misses are single-flight and TTLs carry ±10% jitter (ALGORITHMS §10).

**Redis-ready rules (ADR-027):** these caches, the read counters and rate limits are reached only through the `platform` interfaces; no module holds its own in-memory map; every entry has a TTL and a key named `vc:<module>:<entity>:<id>`; values are serializable; code falls back to the database when the cache is empty or unavailable. Moving them to Redis is then an adapter and a configuration change.

## 8. Configuration (environment variables)

All documented in `deploy/env.example`; none have production defaults for secrets.

| Variable | Purpose |
|---|---|
| `VOCUC_MODE` | `serve` \| `worker` (also the CLI subcommand) |
| `VOCUC_DATABASE_URL`, `VOCUC_DATABASE_MIGRATOR_URL` | app and migration roles |
| `VOCUC_PUBLIC_ORIGIN` | e.g. `https://thuvienvocuc.duckdns.org`; used for CSRF origin check and links in emails |
| `VOCUC_TRUSTED_PROXY` | nginx address allowed to set `X-Real-IP` |
| `VOCUC_COOKIE_KEY`, `VOCUC_MFA_KEY` | secrets (32 bytes, 64 hexadecimal digits): signed cookies, 2FA secrets |
| `VOCUC_SMTP_URL`, `VOCUC_MAIL_FROM` | email |
| `VOCUC_TURNSTILE_SECRET` | captcha (empty = accepts everybody on `localhost`, refuses everybody elsewhere) |
| `VOCUC_MEDIA_DIR`, `VOCUC_MEDIA_PUBLIC_BASE` | storage |
| `VOCUC_REVALIDATE_URL`, `VOCUC_REVALIDATE_SECRET` | Next.js revalidation |
| `VOCUC_CF_ZONE_ID`, `VOCUC_CF_API_TOKEN` | CDN purge (empty = no CDN, test site) |
| `VOCUC_AI_PROVIDER` | `stub` now |
| `VOCUC_LOG_LEVEL`, `VOCUC_SWAGGER_UI` | `info`; Swagger UI `false` in production |

## 9. CLI (`vocuc`)

`serve` · `worker` · `migrate` (run pending migrations with the migrator role) · `admin bootstrap --email` · `openapi` (print contract) · `seed --test-data` (refuses when `VOCUC_PUBLIC_ORIGIN` is the production domain) · `check` (config + database + migration version, used by health checks and deploys).

## 10. Performance budget

| Path | Target (p95, on the VPS) |
|---|---|
| `GET` public catalog endpoint | < 30 ms (cache miss) |
| `GET /me/story-state/{id}` | < 20 ms |
| `POST /comments` | < 50 ms |
| `POST /reads` | < 5 ms (memory only) |
| Login | < 300 ms (Argon2 dominates by design) |
| API memory | < 300 MB steady state (limit 512 MB) |
