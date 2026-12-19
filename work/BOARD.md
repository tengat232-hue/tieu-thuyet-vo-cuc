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
| M0-02 | Rust workspace, `kernel` crate (IDs, errors, `Clock`), backend CI job | be | M0-01 | TODO | — |
| M0-03 | `platform::config`: typed configuration from env, fail fast, `env.example` | be | M0-02 | TODO | — |
| M0-04 | `platform::db`: pool, migration runner, `vocuc migrate` | be | M0-03 | TODO | — |
| M0-05 | `platform::jobs`: queue (SKIP LOCKED, retry, back-off, dead) + `vocuc worker` loop | be | M0-04 | TODO | — |
| M0-06 | `server`: `vocuc serve`, health/ready, request IDs, timeouts, graceful shutdown, OpenAPI generation | be | M0-03 | TODO | — |
| M0-07 | `catalog` schema + chapter block document type with paragraph IDs and validation | be | M0-04 | TODO | — |
| M0-08 | `GET /api/v1/stories/{slug}` | be | M0-06, M0-07 | TODO | — |
| M0-09 | `GET /api/v1/stories/{slug}/chapters/{number}` | be | M0-08 | TODO | — |
| M0-10 | `vocuc publish` CLI → enqueue `chapter.published` | be | M0-05, M0-07 | TODO | — |
| M0-11 | `vocuc seed --test-data` (500 stories × 100 chapters) | be | M0-07 | TODO | — |
| M0-12 | `stats`: `POST /api/v1/reads`, in-memory aggregation, 60 s batch flush | be | M0-06, M0-07 | TODO | — |
| M0-13 | Next.js app skeleton, generated API client, frontend CI job | fe | M0-01, M0-06 | TODO | — |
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

After M0 and the owner's review, the coordinator adds the Release 1 (MVP) modules here, from docs/ROADMAP.md §3.
