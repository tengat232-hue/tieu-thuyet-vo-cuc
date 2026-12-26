# Tiểu Thuyết Vô Cực v2 — Workflow

> This document is the **process reference** for the owner and coordinators. **Executor agents start from [`AGENTS.md`](../AGENTS.md)** at the repository root and the work board [`work/BOARD.md`](../work/BOARD.md); they read this file only if their spec points here. No code is written until the owner approves and explicitly says "start" (gate d).
> Settled context: v2 is built from scratch, v1 code is reference only (ADR-022); approved design = Infinity Orbit coded prototypes (DESIGN-DIRECTION.md); completely free, monetize later; 4 roles: reader, author, staff, admin.
> **Infrastructure target:** a shared Oracle VPS ARM with 3 cores / 16 GB RAM / 136 GB disk (project budget ≈ 6 GB RAM, see [DEPLOYMENT.md](DEPLOYMENT.md)), serving 1,000 concurrent users. Every architecture decision must fit this budget: cache first (Cloudflare CDN for pages, covers and static files; Next.js ISR; in-process API caches), indexed DB queries + connection pool, compressed and resized cover images, per-container resource limits in Docker Compose. See [ARCHITECTURE.md](ARCHITECTURE.md).

---

## 1. Fixed principles

1. **Design first, code second.** Every screen needs an approved Figma design before it is coded. Code follows Figma; no invented UI.
2. **Owner approval gates.** Work must stop and wait for approval at: (a) this workflow, (b) the Figma design of each screen group, (c) the module list, (d) starting to code, (e) merging into the main branch, (f) deploying. No approval = no next step.
3. **Micro-modules.** Each task given to an agent is **one** smallest independently verifiable unit: one function, one API endpoint, one component, one sub-page. If the pass criteria cannot be described in 5 lines, the module is too big — split it further.
4. **No passing tests = not done.** No "code now, test later". A module is complete only when all its tests are green and its report is written.
5. **Reports in `.md` files.** Every result lives in a file, not in an agent's memory. The next agent reads the files and knows the real state.
6. **No scope creep.** An agent does only the module it was given. Problems outside scope go in the report's "Out-of-scope findings" section; the agent does not fix them.
7. **Save tokens.** Reports are short and to the point. Do not send content nobody asked for. Do not redo work that already passed.
8. **Language.** Communication, code, comments, commits, reports, file names: English. Website UI and content: Vietnamese.

---

## 2. Phases

### Phase 0 — System architecture (from scratch)
- v2 is designed from scratch; the v1 code in `backend/` is reference only (DECISIONS ADR-022). Its architecture-level review is in [reports/00-backend-audit.md](../reports/00-backend-audit.md).
- Output: the architecture set — [ARCHITECTURE.md](ARCHITECTURE.md), [DECISIONS.md](DECISIONS.md), [DOMAIN.md](DOMAIN.md), [DATA-MODEL.md](DATA-MODEL.md), [API.md](API.md), [BACKEND.md](BACKEND.md), [FRONTEND-ARCHITECTURE.md](FRONTEND-ARCHITECTURE.md), [SECURITY.md](SECURITY.md), [DEPLOYMENT.md](DEPLOYMENT.md).
- **Gate:** owner approves the architecture set. Changes after approval go through a new ADR.

### Phase 0.5 — Walking skeleton (milestone M0)
- Runs in parallel with Phase 1, right after the architecture is approved (ADR-026, [ROADMAP.md §2](ROADMAP.md)).
- Thinnest end-to-end slice deployed on the test site with real resource limits, then load-tested from outside the server.
- Unstyled screens behind basic auth: the only allowed exception to "design before code".
- Output: `reports/M0-walking-skeleton.md` with measurements and actions for any failed bar.
- **Gate:** owner reviews the M0 report before Phase 4 module work.

### Phase 1 — Finalize Figma designs
- Design the **MVP screens first** ([ROADMAP.md §3.2](ROADMAP.md)): reader (home, genre, story detail, chapter reader, search, bookshelf, profile), Studio, moderation queue, admin users/audit/flags. Release 2 screens follow later.
- Who produces the designs is an open owner decision (ROADMAP.md §5: designer, coded prototypes approved in the browser, or a mix).
- Every screen has a laptop + phone version.
- Extract design tokens from Figma: colors, fonts, spacing, radius, shadows → `reports/01-design-tokens.md`.
- **Gate:** each screen group.

### Phase 2 — Screen ↔ API mapping
- Frontend architecture and the API catalogue are already designed in Phase 0 (FRONTEND-ARCHITECTURE.md, API.md).
- Build a mapping table from the approved Figma screens: which endpoints each screen calls; any gap becomes an ADR or an API.md change before modules are cut.
- **Gate:** mapping table.

### Phase 3 — Split into modules
- All **MVP** work (ROADMAP.md §3) is split into a list of micro-modules, each with an ID (e.g. `FE-014`, `BE-007`, `OPS-003`), dependencies stated explicitly, and order following the dependencies. Release 2 modules are added to `MODULES.md` after the MVP ships.
- Suggested build order: (1) extend the M0 skeleton: CI, `deploy/`, local Compose; (2) complete `kernel` + `platform` (config, db, jobs, ports); (3) `identity`; (4) `catalog` + `media`; (5) reader pages; (6) `library`, `community`, `stats`; (7) `discovery`, `notify`; (8) Studio; (9) `moderation`, `governance`, Staff/Admin screens; (10) load tests and launch hardening.
- Modules are listed in `work/BOARD.md`; finished ones each have a file `work/done/<ID>.md`; live status comes from `scripts/board.py`; each has a spec in `work/specs/` (ADR-034).
- **Gate:** module list.

### Phase 4 — Module execution loop
Each module follows the loop in section 4 exactly. Independent modules may run in parallel with several agents, but each module has one agent responsible until it is finished.

### Phase 5 — Integration & full testing
- Combine modules and run end-to-end tests of the main flows: sign up → read a story → comment; author publishes a chapter → staff approves → it appears; admin assigns permissions → staff are limited to exactly those permissions.
- Check performance (1,000-concurrent load test with the realistic peak profile and the origin-only run, pass bar in ARCHITECTURE §6 and §6.1), basic security, and visual match with Figma.
- **Gate:** full test results.

### Phase 6 — Deploy
- Follow [DEPLOYMENT.md](DEPLOYMENT.md): ARM64 images from CI (never build on the server), Docker Compose behind the host nginx, 100% environment-variable configuration, HTTPS, backups.
- Host-wide changes (kernel tuning, nginx config, other workloads) each need explicit owner approval — the machine is shared with other sites and services.
- **Gate:** before deploying and after checking the live system.

---

## 3. Definition of a module

A valid module must meet **all** of the following:

| Criterion | Limit |
|---|---|
| Scope | 1 function / 1 endpoint / 1 component / 1 sub-page |
| Files touched | At most **6 files** in total (test files not counted), all inside **one backend module crate** or one frontend route group/component folder. A backend endpoint is typically `domain/`, `app/`, `infra/`, `http/` files of one module (BACKEND §2); a frontend component is usually 1–3 files. Needing more than 6 files, or two modules, means the module is too big |
| Input – output | Describable in short, unambiguous text |
| Verification | Has automated tests with a clear pass/fail result |
| Dependencies | Depends only on modules that have passed |
| Duration | One agent finishes it in one working session |

Examples of the right size:
- `BE-012` — Endpoint `GET /api/v1/stories/{id}/chapters` returns a paginated chapter list.
- `FE-021` — Component `CoverCard` shows cover, title, author and rating exactly as in Figma.
- `FE-034` — Function `formatViews(128400)` returns `"128,4N"` (Vietnamese number format, see `docs/frontend/05-COPY-AND-STATES.md`).

Examples of modules that are too big (must be split): "Build the home page", "Build the auth system", "Build the admin dashboard".

---

## 4. Mandatory loop for every module

```
0. ORIENT+CLAIM → work/BOARD.md, pick the first eligible READY module, claim it with a unique branch push (AGENTS.md §3–4)
1. READ SPEC     → work/specs/<ID>.md + ONLY its Context pack (AGENTS.md §2 context budget)
2. WRITE TESTS   → Write tests first; run them to confirm they fail (no code yet)
3. MINIMAL CODE  → Write only enough code to turn the tests green; nothing beyond the spec
4. RUN TESTS     → All tests of the module + regression tests of related modules
5. SELF-REVIEW   → Check against spec, Figma and code rules; fix any deviation
6. REPORT        → reports/<ID>.md from work/templates/REPORT.md, with the Interface section and real output for every Definition-of-Done item (AGENTS.md §5)
7. UPDATE        → in the same PR: add work/done/<ID>.md (never edit a shared status file)
8. VERIFY        → a fresh-context verifier re-runs everything (work/templates/VERIFY.md); the owner merges — merging = done
9. STOP          → one module per session
```

When a test fails:
- Fix the code, never the test to make it pass — unless the spec is wrong; then stop and report so the owner decides.
- More than 3 fix rounds without a clear cause: stop, write a FAIL report with analysis, and wait for direction. No blind guessing.
- A FAILED module is not merged, and no module may depend on it.

---

## 5. Test strategy by layer

| Layer | Suggested tool | Required for |
|---|---|---|
| Backend unit tests | `cargo test` | Every domain rule, validation, state transition, permission check |
| Backend integration tests | `cargo test` against a real PostgreSQL (one database per test, created from a migrated template) | Every use case, including transactions, jobs enqueued and audit entries |
| API contract tests | The access table test over all routes of `openapi.json` (PL-02), plus hand-written HTTP smoke tests per endpoint | Every endpoint: status codes, JSON shape, access levels, CSRF, rate-limit class |
| Contract drift | CI regenerates `openapi.json` and the frontend types | Every PR (fails on difference) |
| Frontend unit tests | Vitest | Utility functions, formatters, block renderer, hooks |
| Component tests | Vitest + Testing Library | Components render correct data and empty/error/loading states |
| Figma comparison | Playwright screenshots compared with Figma frames | Every screen, laptop and phone |
| Accessibility | axe in Playwright | Every screen, no serious violations |
| End-to-end tests | Playwright against the full local stack | Main flows for all roles (Phase 5) |
| Performance | k6 load tests (ARCHITECTURE §6); bundle-size report (chapter page first-party JS < 50 KB gzipped) | Phase 5 milestone; bundle size on every frontend PR |
| Security | `cargo audit`, `pnpm audit`, review against SECURITY.md (access level, rate class, body limit, cache policy, audit declared) | Every PR; every endpoint that writes data |

Test rules:
- Every module has at least: 1 happy-path test, 1 edge-case test (empty data / limits), and 1 error test (wrong permission / not found) where applicable.
- Tests must be re-runnable with a single command, written in the report.
- Do not mock what can be tested for real (especially the database and permissions).

---

## 6. Reports and status tracking

### Status tracking (ADR-034)

| File | Contents | Who reads it |
|---|---|---|
| `work/BOARD.md` | project state, gates, the module list in priority order; **no statuses** (edited only by the chief engineer and the owner) | every agent, every session |
| `scripts/board.py` | live status of every module, computed from `acceptance/packs/` and `work/done/` | every agent, every session |
| `work/done/<ID>.md` | one file per finished module: one line with its report link and a one-line interface summary (format in `work/DONE.md`) | only to check a dependency |
| `work/specs/<ID>.md` | the module's goal, Context pack, interfaces it may use, File scope, acceptance criteria, required tests | the agent doing that module |
| `reports/<ID>.md` | evidence + **Interface** section | verifier; later agents read only the Interface section |
| remote branch `module/<id>-*` | the claim ("in progress") — atomic lock | agents picking work |

`MODULES.md` from earlier drafts is replaced by `work/BOARD.md` + `work/done/`.

The report template below is kept as a summary; the authoritative template is `work/templates/REPORT.md`.

### `reports/<module-id>.md` — mandatory report template
```markdown
# <ID> — <Module name>
- Status: PASS / FAIL
- Agent: <name>
- Date: <yyyy-mm-dd>

## What was done
- (short bullets, within spec scope)

## Tests run
| Command | Result | Notes |
|---|---|---|
| cargo test ... | 12/12 pass | |

## Evidence
- (test output, Figma comparison screenshots for UI)

## Out-of-scope findings
- (problems noticed but not fixed; leave empty if none)

## Remaining risks
- (anything uncertain; leave empty if none)
```

Report rules:
- Reports are written **after** tests have run, using real numbers, not estimates.
- A module gets its `work/done/<ID>.md` only in its PR, which also contains the PASS report; merging after verification is what marks it done.
- A false report (marking pass without testing) is the most serious agent error.

---

## 7. Git / GitHub rules

- One branch per module: `module/<id>-<short-name>` (e.g. `module/m0-08-get-story`); the first commit is the unique claim commit (AGENTS.md §4). Spec PRs use `spec/<id>`.
- A commit contains only that module's changes + tests + report.
- Commit message: `<ID>: <short description>` (e.g. `FE-021: CoverCard matching Figma`).
- Merge into the main branch only when: tests are green, the report is written, and the merge gate is approved.
- Never commit secrets; never hardcode domains/IPs/keys — configure via environment variables.

---

## 8. Roles and responsibilities

| Role | Responsibilities |
|---|---|
| Owner | Approves gates, settles product/design decisions, decides when specs conflict |
| Coordinator agent | Splits work into modules, writes specs (`work/templates/SPEC.md`) with a minimal Context pack and copied interfaces, keeps `work/BOARD.md` ordered, releases stale claims; does not code a module it specified |
| Executor agent | Follows `AGENTS.md`: one module per session, context budget, Definition of Done, honest report, stop |
| Verifier agent | Fresh context; re-runs the report with `work/templates/VERIFY.md`; approves or requests changes; never fixes the code itself |

How to assign work to an executor agent (do not hand over the solution):
> **Goal:** what the module must achieve. **Problem:** the architectural/technical difficulty to solve. **Non-negotiable constraints:** spec, Figma, required tests, file scope. The agent works out the approach itself.

---

## 9. Next steps (awaiting approval)

1. Owner approves/adjusts this workflow.
2. Owner approves the Phase 0 architecture set (from scratch), including ROADMAP.md (MVP scope + walking skeleton).
3. Owner decides who produces the screen designs (ROADMAP.md §5).
4. In parallel: M0 walking skeleton (Phase 0.5) and Phase 1 MVP screen designs.
5. Owner reviews the M0 report; then Phase 2 mapping table, Phase 3 MVP module list (`work/BOARD.md`), and approval to start Phase 4.
