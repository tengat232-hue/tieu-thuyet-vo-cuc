# Work board

The only status file agents read. It holds the project state and the **open** modules only; finished modules move to `DONE.md` in the PR that completes them. Keep this file short.

## Project state

- **Phase:** design approved; **M0 walking skeleton in progress** (docs/ROADMAP.md §2). All M0 specs written (37 modules incl. checkpoints); every row below can be claimed once its dependencies are in DONE.md.
- **Updated:** 2026-12-20. **ADR-048:** the chief engineer writes every module's acceptance tests (`acceptance/packs/<ID>/`); a module is `READY` only when its pack is on `main`.

## Gates (owner approval, see docs/WORKFLOW.md §1)

| Gate | State |
|---|---|
| (a) workflow and agent protocol (AGENTS.md) | approved 2026-12-19 |
| (c) M0 module list below | approved 2026-12-19 |
| (d) start coding | **approved 2026-12-19** for M0 modules whose spec is approved |
| integration contract (docs/INTEGRATION.md, ADR-035) | approved 2026-12-19 — specs from M0-02 on copy their interfaces from it |
| branch protection on `main`: PR required; guard, acceptance, backend, docs, vectors and mutation checks required; enforced for admins (ADR-048) | **enabled 2026-12-20** |
| server change: install nginx block + run containers on the test site (M0-22) | not yet — owner gives go-ahead when M0-22 starts |

## Statuses

`TODO` = needs a spec · `TESTS` = spec approved, waiting for its acceptance pack (ADR-048). **A coder cannot claim it; a test author can** (docs/TEST-AUTHOR-GUIDE.md) · `READY` = spec approved and pack on `main`, can be claimed · `BLOCKED` = see note · `FAILED` = see report.
"In progress" is not written here: a remote branch `module/<id>-*` means claimed (AGENTS.md §4).

## Open modules (order = priority; take the first eligible row)

| ID | Title | Layer | Depends on | Status | Spec |
|---|---|---|---|---|---|
| M0-28 | Kernel: Vietnamese text/slugs, CacheTag, Event trait | be | M0-02 | READY | [M0-28](specs/M0-28.md) |
| M0-07 | Kernel: BlockDocument + validation | be | M0-02 | READY | [M0-07](specs/M0-07.md) |
| M0-03 | platform: config from env + telemetry | be | M0-02 | READY | [M0-03](specs/M0-03.md) |
| M0-04 | platform: DB pool, migrations, schema per module, test databases | be | M0-03, M0-25 | READY | [M0-04](specs/M0-04.md) |
| M0-05 | platform: job queue, worker loop, scheduler | be | M0-04 | TESTS | [M0-05](specs/M0-05.md) |
| M0-29 | platform: events fan-out, ModuleDef, AppState | be | M0-05, M0-27, M0-28 | TESTS | [M0-29](specs/M0-29.md) |
| M0-30 | platform: PageRevalidator port + Next.js adapter + fake | be | M0-03, M0-28 | TESTS | [M0-30](specs/M0-30.md) |
| M0-06 | server: `vocuc` binary, middleware, health/ready, OpenAPI | be | M0-04, M0-05, M0-29 | TESTS | [M0-06](specs/M0-06.md) |
| M0-26 | catalog: M0 schema, repositories, read facades | be | M0-29, M0-07 | TESTS | [M0-26](specs/M0-26.md) |
| M0-08 | `GET /api/v1/stories/{slug}` | be | M0-06, M0-26 | TESTS | [M0-08](specs/M0-08.md) |
| M0-09 | `GET /api/v1/stories/{slug}/chapters/{number}` | be | M0-08 | TESTS | [M0-09](specs/M0-09.md) |
| M0-10 | `vocuc publish` + event `catalog.chapter_published.v1` | be | M0-26, M0-06 | TESTS | [M0-10](specs/M0-10.md) |
| M0-11 | `vocuc seed --test-data` (500 × 100) | be | M0-26, M0-28 | TESTS | [M0-11](specs/M0-11.md) |
| M0-12 | stats: schema, aggregator, 60 s flush, partitions | be | M0-26, M0-05 | TESTS | [M0-12](specs/M0-12.md) |
| M0-31 | `POST /api/v1/reads` + device key + flush timer | be | M0-12, M0-06 | TESTS | [M0-31](specs/M0-31.md) |
| M0-18 | catalog handler `revalidate_pages` (revalidate → warm) | be | M0-10, M0-30 | TESTS | [M0-18](specs/M0-18.md) |
| M0-33 | Architecture tests (graph, public surface, schema ownership) | be | M0-26, M0-12 | TESTS | [M0-33](specs/M0-33.md) |
| M0-13 | Next.js skeleton, tooling, frontend CI | fe | M0-01, M0-25 | TESTS | [M0-13](specs/M0-13.md) |
| M0-32 | API client, generated types, cache tags, error codes | fe | M0-13, M0-09 | TESTS | [M0-32](specs/M0-32.md) |
| M0-14 | Chapter block renderer | fe | M0-32 | TESTS | [M0-14](specs/M0-14.md) |
| M0-15 | Story page (ISR) | fe | M0-32 | TESTS | [M0-15](specs/M0-15.md) |
| M0-16 | Chapter page (on-demand ISR) + read beacon | fe | M0-14, M0-31, M0-32 | TESTS | [M0-16](specs/M0-16.md) |
| M0-17 | Revalidation route `POST /api/revalidate` | fe | M0-32 | TESTS | [M0-17](specs/M0-17.md) |
| M0-19 | Container images (arm64) + release workflow | ops | M0-06, M0-13 | TESTS | [M0-19](specs/M0-19.md) |
| M0-20 | Compose stack: limits, health checks, log rotation | ops | M0-19 | TESTS | [M0-20](specs/M0-20.md) |
| M0-21 | nginx server block for the test site (repo file, container-tested) | ops | M0-20 | TESTS | [M0-21](specs/M0-21.md) |
| IC-1 | Checkpoint: seeded data through the API matches OpenAPI | e2e | M0-08, M0-09, M0-11 | TESTS | [IC-1](specs/IC-1.md) |
| IC-2 | Checkpoint: Next.js renders from the API, served from ISR | e2e | IC-1, M0-15, M0-16 | TESTS | [IC-2](specs/IC-2.md) |
| IC-3 | Checkpoint: publish → revalidate → warm → visible, one render | e2e | IC-2, M0-10, M0-17, M0-18 | TESTS | [IC-3](specs/IC-3.md) |
| IC-4 | Checkpoint: 1,000 beacons → exact deduplicated counts | e2e | M0-31 | TESTS | [IC-4](specs/IC-4.md) |
| M0-22 | Deploy to the test site | ops | M0-20, M0-21, M0-11 | TESTS — execution needs the owner's go-ahead (server change) | [M0-22](specs/M0-22.md) |
| M0-23 | k6 scripts for L1–L6 | load | M0-16 | TESTS | [M0-23](specs/M0-23.md) |
| M0-24 | Run L1–L6 from outside the VPS; M0 report | load | M0-22, M0-23, IC-3, IC-4 | TESTS — needs owner go-ahead for the run window + GitHub secret | [M0-24](specs/M0-24.md) |

## Release 1 epics (split into modules just in time after IC-3, ADR-043)

| Epic | Prefix | Depends on | Content (details: reports/02-architecture-gap-review.md G5) |
|---|---|---|---|
| E1 Platform completion | PL- | M0 | sessions store, rate limits, cache, counters, event fan-out, ports |
| E2 Governance | GV- | E1 | audit, settings, flags, announcement |
| E3 Identity | ID- | E2 | auth, email verify/reset, CSRF, roles + bundles, 2FA, sanctions, deletion (phone verification deferred, ADR-036) |
| E4 Media | MD- | E3 | presigned uploads, validation, processing, variants, OG image, DOCX/EPUB/TXT/MD import, author exports (MEDIA.md §12, v1 row) |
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
