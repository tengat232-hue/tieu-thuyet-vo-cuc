# 00 — Backend audit (Phase 0, architecture level)

- Status: **SUPERSEDED IN PART** — architecture-level review complete; the owner decided on 2026-12-19 to design v2 **from scratch** (DECISIONS ADR-022)
- Agent: Claude Code (Opus 5.5)
- Date: 2026-12-19
- Subject: `backend/` (v1 Rust workspace, commit `c615b4c`)

## Update 2026-12-19 — decision changed

The verdict below ("reuse v1") is **superseded**: the owner asked for a from-scratch design. The v2 architecture is now defined in `docs/ARCHITECTURE.md` and the documents it links. v1 is reference material only: when a v2 module is built, v1 code may be copied where it already matches the module spec (candidates: Argon2 hashing, error envelope, genre seed data). The code-level review list in §7 is therefore no longer required; individual v1 pieces are reviewed only when a module wants to reuse them.

The findings remain useful as a checklist of what v2 does differently: admin bootstrap by CLI (F1), real test suite (F2), capabilities (F4), beacon-based read counting (F5), migrations as a deploy step (F6), cursor pagination (F7), real-IP rate limiting (F8), Swagger off in production (F9), Postgres-only (F10).

> Section references below (`ARCHITECTURE §n`) point to the version of ARCHITECTURE.md at the time of this report (commit `767bb3b`); the from-scratch rewrite renumbered it.

## Scope and method

By owner instruction, **source code was not read** (to save tokens). This review used only:
- `backend/README.md` (implementation status as stated by the v1 author)
- `Cargo.toml` manifests (workspace + `api`, `app`, `adapters` dependencies)
- `Dockerfile` instructions, file and folder names
- Counts without reading: test markers (`#[test]` / `#[tokio::test]`) and `CREATE TABLE` statements

Everything the v1 README marks as "done" is therefore **claimed, not verified**. Items that need the code to confirm are listed in §6.

## 1. What exists

| Area | Finding |
|---|---|
| Layout | Cargo workspace, 6 crates: `common`, `domain`, `ports`, `adapters`, `app`, `api` — one-way dependencies `api → app → domain`, `app → ports ← adapters` |
| Stack | Axum 0.8, Tokio, tower-http (CORS, trace), SQLx 0.8 (Postgres + SQLite features, rustls, migrate), utoipa 5 + Swagger UI, Argon2, jsonwebtoken 9 (HS256) |
| Ports | `db`, `cache`, `storage`, `ai` |
| Adapters | `postgres` (real), `sqlite` (stub), `cache_noop`, `storage_stub`, `ai_stub` |
| Use-cases (`app`) | admin, audit, auth, chapter, comment, interaction, moderation, ranking, story, studio, taxonomy, tokens |
| Routes (`api`) | admin, auth, chapters, comments, genres_tags, health, interactions, rankings, stories, studio, uploads |
| Middleware | auth, rate_limit (per IP, in-process), request_id |
| Database | 2 migrations: `0001_init.sql` (21 tables), `0002_seed_genres.sql` (29 Vietnamese genres) |
| Container | multi-stage Dockerfile (`rust:1.89-bookworm` → `debian:bookworm-slim`), runs as non-root user `ttvc`, port 8080 |
| Tests | **4 unit tests** (2 in `domain/entities.rs`, 2 in `domain/values.rs`); no `tests/` folder, no HTTP smoke tests |

Features the v1 README marks done: auth (register/login/refresh rotation in httpOnly cookie/logout/me), stories (create, approved-only public view, edit, submit for review with AI pre-screen stub), chapters (add, list, read with IP-hash view dedupe), 2-level genres + tags, story and paragraph comments with hiding, like, rating 1–5, favorites by collection, rankings (top views, top ratings with ≥ 10 ratings), studio stats, admin (reports, resolve, users, role change, ban with self-protection guards, audit log), error envelope with request ID, CORS allowlist from env, ownership checks.

## 2. Verdict

**Reuse v1.** Its structure is the one ARCHITECTURE §4 describes, so v2 extends it instead of replacing it. The gaps below are additions and targeted changes, not a rewrite.

## 3. Keep

- Workspace layout and dependency direction (ports & adapters).
- Stack choices: Axum, SQLx/Postgres, Argon2, utoipa/OpenAPI, `/api/v1` prefix.
- Error envelope `{error:{code,message,request_id}}` + `X-Request-ID`.
- Refresh-token rotation in httpOnly cookies (verify reuse detection, §6).
- Audit log on admin actions; admin guards (no self-ban, no self-demotion, never zero admins).
- Story moderation flow (submit → AI pre-screen stub → pending human review), matching "first story moderated".
- Ports for storage, cache and AI (stubs are fine until those features are built).
- Genre seed data; non-root multi-stage Dockerfile.

## 4. Fix (change to match v2)

| # | Area | v1 now | v2 target | Priority |
|---|---|---|---|---|
| F1 | Admin bootstrap | **First account to register becomes admin** | One-time bootstrap via CLI command or env variable on the server; registration never grants admin | **Blocker before the test site is public** |
| F2 | Tests | 4 unit tests; the "40 smoke tests" in the docs are not in the repo | HTTP smoke/contract tests against a real DB for every endpoint (WORKFLOW §5) | **Blocker for Phase 4** (no safety net for changes) |
| F3 | Missing files | README refers to a root `docker compose` file and `.env.example`; neither exists (and the path `../../.env.example` points outside the repo) | Add `.env.example` documenting every variable; Compose per DEPLOYMENT.md | High |
| F4 | Permissions | Role ladder (reader/author/mod/admin, "mod+") | Capability-based RBAC: roles are bundles of capabilities, editable by admin (ARCHITECTURE §4) | High |
| F5 | Chapter view counting | One DB write per full chapter read, dedupe by IP hash | Chapter pages are served from ISR/CDN and never reach the API; reads reported by a client beacon, buffered in Redis, flushed every 5 min; dedupe per account / device + IP (ARCHITECTURE §6.1, §13). IP-only dedupe undercounts mobile users behind shared IPs | High |
| F6 | Migrations | Run automatically at API startup | Separate one-off step before deploy; expand/contract compatible (DEPLOYMENT.md §6). Keep auto-run as an opt-in flag for local dev | Medium |
| F7 | Pagination | limit/offset | Cursor pagination, max page size 50 (already a v1 TODO) | Medium |
| F8 | Rate limiting | Per IP, in-process | Keep in-process for one instance, but key on the real client IP from nginx (`X-Real-IP`, set from `CF-Connecting-IP` behind Cloudflare); add per-account limits; Redis-backed when a second API copy exists | Medium |
| F9 | API docs | Swagger UI always on at `/api-docs` | Off in production (or behind admin auth); on in dev/test | Medium |
| F10 | SQLite | Stub adapter, but SQLx `sqlite` feature compiled in | Remove the stub and the feature: v2 is Postgres-only (faster builds, smaller binary); the DB port still allows another adapter later | Low |
| F11 | Language | Backend README in Vietnamese | Project artifacts in English (README rule 7) | Low |

## 5. Add (needed by v2, absent from v1)

| Area | Notes / design reference |
|---|---|
| Search | Postgres FTS (`simple` + `unaccent` + `pg_trgm`) behind a `SearchPort` — ARCHITECTURE §13 |
| Bookshelf & reading progress | reading / favorites / history, progress sync ≤ 1 per 60s — 04-READER §4 |
| Follows & notifications | new chapters, replies; notifications sent after page warm-up, staggered — ARCHITECTURE §6.1 |
| Scheduled chapter publishing | Author Studio — 03-SCREENS §3 |
| Chapter versions + stable paragraph IDs | so paragraph comments survive edits — ARCHITECTURE §5 |
| Transactional outbox | domain events, revalidation webhook + CDN purge — ARCHITECTURE §4 |
| Hot ranking with time decay | Redis sorted sets, admin-tunable weights — ARCHITECTURE §13 |
| CSRF protection | SameSite cookies + double-submit token + Origin check — ARCHITECTURE §7 |
| Per-user state endpoint | one `me/story/{id}` call per page — ARCHITECTURE §6.1 rule 4 |
| Shared comment-count endpoint | per chapter, publicly cacheable — 04-READER §6 |
| Password reset, staff moderation queue with soft lock | 03-SCREENS §4 |
| Feature flags, admin re-auth for sensitive changes | ARCHITECTURE §4, §7 |
| Fill existing ports | Redis cache adapter, S3-compatible storage + upload pipeline (`POST /uploads` returns 501 today), real AI moderation provider later |
| Health/readiness for Compose | container health check (Dockerfile has none; can live in Compose) |

## 6. Drop

- `adapters::sqlite` stub and the SQLx `sqlite` feature (F10).
- "First user becomes admin" (F1).

## 7. Needs code-level review (not answered by this report)

To be done **one area at a time**, only with owner approval, to keep token use low:

1. **Auth:** refresh-token storage and reuse detection; cookie flags (`Secure`, `SameSite`, path); JWT expiry values; lockout/backoff.
2. **Chapters & comments:** how paragraph comments are anchored (paragraph index? text hash?) and what happens on edit; chapter text sanitization.
3. **Schema:** map the 21 tables against the v2 data model (ARCHITECTURE §5); indexes on hot paths.
4. **Authorization:** where role checks live; how hard switching to capabilities is (F4).
5. **Rate limiting & IP handling:** which header is trusted for the client IP.
6. **Moderation & audit:** before/after values recorded; coverage of staff actions.

## Out-of-scope findings

- The backend was pushed directly to `main` without a pull request. Acceptable as an initial import; later changes should follow WORKFLOW §7 (branch + PR + approval).

## Remaining risks

- Features listed as "done" in the v1 README are unverified until tests exist (F2) or the code is reviewed (§7).
