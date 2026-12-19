# Work board

The only status file agents read. It holds the project state and the **open** modules only; finished modules move to `DONE.md` in the PR that completes them. Keep this file short.

## Project state

- **Phase:** design approved; **M0 walking skeleton in progress** (docs/ROADMAP.md §2). Specs are still needed for M0-02 onward (coordinator or any agent: AGENTS.md §3).
- **Updated:** 2026-12-19

## Gates (owner approval, see docs/WORKFLOW.md §1)

| Gate | State |
|---|---|
| (a) workflow and agent protocol (AGENTS.md) | approved 2026-12-19 |
| (c) M0 module list below | approved 2026-12-19 |
| (d) start coding | **approved 2026-12-19** for M0 modules whose spec is approved |
| integration contract (docs/INTEGRATION.md, ADR-035) | approved 2026-12-19 — specs from M0-02 on copy their interfaces from it |
| server change: nginx block for the test site (M0-21) | not approved |

## Statuses

`TODO` = needs a spec · `READY` = spec approved, can be claimed · `BLOCKED` = see note · `FAILED` = see report.
"In progress" is not written here: a remote branch `module/<id>-*` means claimed (AGENTS.md §4).

## Open modules (order = priority; take the first eligible row)

| ID | Title | Layer | Depends on | Status | Spec |
|---|---|---|---|---|---|
| M0-01 | Repository layout; v1 code moved to `legacy/` | ops | — | READY | [M0-01](specs/M0-01.md) |
| M0-25 | Local dev stack (`compose.dev.yml`, PostgreSQL 18, Mailpit) + root `justfile` command contract (ADR-037) | ops | M0-01 | TODO | — |
| M0-02 | Rust workspace, `kernel` crate (INTEGRATION §3), `rust-toolchain.toml`, backend CI job (ADR-038) | be | M0-01, M0-25 | TODO | — |
| M0-03 | `platform::config`: typed configuration from env, fail fast, `env.example` | be | M0-02 | TODO | — |
| M0-04 | `platform::db`: pool, migration runner, `vocuc migrate`, one schema per module | be | M0-03, M0-25 | TODO | — |
| M0-05 | `platform::jobs`: queue (SKIP LOCKED, retry, back-off, dead) + `vocuc worker` loop | be | M0-04 | TODO | — |
| M0-06 | `server`: `vocuc serve`, health/ready, request IDs, timeouts, graceful shutdown, OpenAPI generation | be | M0-03 | TODO | — |
| M0-07 | `catalog` schema + chapter block document type with paragraph IDs and validation | be | M0-04 | TODO | — |
| M0-08 | `GET /api/v1/stories/{slug}` | be | M0-06, M0-07 | TODO | — |
| M0-09 | `GET /api/v1/stories/{slug}/chapters/{number}` | be | M0-08 | TODO | — |
| M0-10 | `vocuc publish` CLI → enqueue `chapter.published` | be | M0-05, M0-07 | TODO | — |
| M0-11 | `vocuc seed --test-data` (500 stories × 100 chapters) | be | M0-07 | TODO | — |
| M0-12 | `stats`: `POST /api/v1/reads`, in-memory aggregation, 60 s batch flush | be | M0-06, M0-07 | TODO | — |
| M0-13 | Next.js app skeleton, `.node-version`, generated API client, frontend CI job | fe | M0-01, M0-06, M0-25 | TODO | — |
| M0-14 | Chapter block renderer component | fe | M0-13 | TODO | — |
| M0-15 | Story page (ISR) | fe | M0-08, M0-13 | TODO | — |
| M0-16 | Chapter page (ISR) + read beacon | fe | M0-09, M0-12, M0-14 | TODO | — |
| M0-17 | Revalidation route (secret-protected) | fe | M0-13 | TODO | — |
| M0-18 | Worker handler `chapter.published` → revalidate + warm | be | M0-05, M0-17 | TODO | — |
| M0-19 | Dockerfiles (arm64) + CI image build to GHCR | ops | M0-06, M0-13 | TODO | — |
| M0-20 | Compose file: limits, health checks, log rotation, 127.0.0.1 ports | ops | M0-19 | TODO | — |
| M0-21 | nginx server block for the test site (micro-cache, basic auth) | ops | M0-20 | BLOCKED: server change needs owner approval | — |
| M0-22 | Deploy to the test site (pull + up + migrate + seed) | ops | M0-20, M0-21, M0-11 | TODO | — |
| IC-1 | Checkpoint: seed → story and chapter through the API, shapes match OpenAPI | e2e | M0-08, M0-09, M0-11 | TODO | — |
| IC-2 | Checkpoint: Next.js renders story/chapter from the API; repeat request served by ISR | e2e | IC-1, M0-15, M0-16 | TODO | — |
| IC-3 | Checkpoint: publish → event → revalidate → warm → new chapter visible, exactly one render | e2e | IC-2, M0-10, M0-17, M0-18 | TODO | — |
| IC-4 | Checkpoint: 1,000 beacons → 60 s flush → exact deduplicated counts | e2e | M0-12 | TODO | — |
| M0-23 | k6 scripts for scenarios L1–L6 | load | M0-16 | TODO | — |
| M0-24 | Run L1–L6 from outside the VPS; write `reports/M0-walking-skeleton.md` | load | M0-22, M0-23, IC-3, IC-4 | TODO | — |

## Release 1 epics (split into modules just in time after IC-3, ADR-043)

| Epic | Prefix | Depends on | Content (details: reports/02-architecture-gap-review.md G5) |
|---|---|---|---|
| E1 Platform completion | PL- | M0 | sessions store, rate limits, cache, counters, event fan-out, ports |
| E2 Governance | GV- | E1 | audit, settings, flags, announcement |
| E3 Identity | ID- | E2 | auth, email verify/reset, CSRF, roles + bundles, 2FA, sanctions, deletion (phone verification deferred, ADR-036) |
| E4 Media | MD- | E3 | upload, processing, variants, OG image |
| E5 Catalog | CT- | E3, E4 | genres, tags, author profile, Studio CRUD, autosave, publish, milestones, search, listings |
| E6 Library | LB- | E5 | shelf, progress, read markers, bookmarks, guest merge |
| E7 Community | CM- | E5 | paragraph comments, replies, author replies, ratings, follows |
| E8 Stats | ST- | E6, E7 | counters, daily stats, heat, presence, Studio stats |
| E9 Discovery | DS- | E8 | rankings with movement, search endpoints, related stories |
| E10 Notify | NT- | E7 | new-chapter fan-out, notifications, auth emails |
| E11 Moderation | MO- | E7 | reports, queue, decisions, pre-review, takedown |
| E12 Console | CO- | E8, E11 | control-room endpoints |
| E13 Frontend foundation | FE- | M0 | production tokens, shells, navigation, error dictionary, motion primitives |
| E14 Screens | UI- | E13 + backend epics | approved prototype screens as components and sub-pages |
| E15 Operations | OP- | M0 | production Compose, Cloudflare, R2 backups + restore drill, alerts, runbook, deploy script |
| E16 Integration and launch | IC-, LT- | all | flow checkpoints, load tests, security review, legal gate |
