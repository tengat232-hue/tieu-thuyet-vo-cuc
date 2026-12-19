# Tiểu Thuyết Vô Cực v2 — Workflow

> This document is the **rulebook** for every AI agent working on the project. No code is written until the owner approves this document and explicitly says "start".
> Settled context: reuse the existing Rust backend; redesign the frontend in Figma first (gold – white – sea-blue, phone + laptop); completely free, monetize later; 4 roles: reader, author, staff, admin.
> **Infrastructure target:** a shared Oracle VPS ARM with 3 cores / 16 GB RAM / 136 GB disk (project budget ≈ 6 GB RAM, see [DEPLOYMENT.md](DEPLOYMENT.md)), serving 1,000 concurrent users. Every architecture decision must fit this budget: cache first (Cloudflare CDN for pages, covers and static files; Next.js ISR; Redis), indexed DB queries + connection pool, compressed and resized cover images, per-container resource limits in Docker Compose. See [ARCHITECTURE.md](ARCHITECTURE.md).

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

### Phase 0 — Audit the existing Rust backend
- The v1 backend is in `backend/`. Architecture-level audit done: [reports/00-backend-audit.md](../reports/00-backend-audit.md). Remaining: code-level review one area at a time (report §7), each with owner approval.
- List every crate, endpoint, table and existing test. Note: the repo has 4 unit tests; the 40 smoke tests mentioned earlier are not present and must be (re)written (report F2).
- Compare against v2 needs (4 roles, staff + permissions, moderation, audit log) and against [ARCHITECTURE.md](ARCHITECTURE.md).
- Output: report `reports/00-backend-audit.md` stating what to keep, fix, add and drop.
- **Gate:** owner approves the keep/fix/add/drop list.

### Phase 1 — Finalize Figma designs
- Design all screen groups: reader (home, genre, story detail, chapter reader, bookshelf, profile), author (Author Studio), staff (moderation queue), admin (dashboard, permissions).
- Every screen has a laptop + phone version.
- Extract design tokens from Figma: colors, fonts, spacing, radius, shadows → `reports/01-design-tokens.md`.
- **Gate:** each screen group.

### Phase 2 — Frontend architecture & API contract
- The stack is already decided (Next.js App Router + TypeScript + Tailwind; see README). This phase settles folder structure, API calling, state management and authentication details.
- Build a mapping table: which endpoints each screen needs; every missing endpoint becomes its own backend module.
- **Gate:** architecture details + mapping table.

### Phase 3 — Split into modules
- All work is split into a list of micro-modules, each with an ID (e.g. `FE-014`, `BE-007`), dependencies stated explicitly, and order following the dependencies.
- The list lives in `MODULES.md`, the single source of truth for status.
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
| Files touched | At most **1 file per layer and at most 6 files** in total (test files not counted). A backend endpoint naturally spans layers (`api` route/DTO, `app` use-case, `ports` trait, `adapters` implementation, `domain` rule); a frontend component is usually 1–3 files. Needing more than 6 files means the module is too big |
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
1. READ SPEC     → Read the module spec in MODULES.md + the related Figma design
2. WRITE TESTS   → Write tests first; run them to confirm they fail (no code yet)
3. MINIMAL CODE  → Write only enough code to turn the tests green; nothing beyond the spec
4. RUN TESTS     → All tests of the module + regression tests of related modules
5. SELF-REVIEW   → Check against spec, Figma and code rules; fix any deviation
6. REPORT        → Write reports/<module-id>.md using the template in section 6
7. UPDATE        → Set the module status in MODULES.md to PASS
8. STOP          → Do not pick up the next module until it is assigned
```

When a test fails:
- Fix the code, never the test to make it pass — unless the spec is wrong; then stop and report so the owner decides.
- More than 3 fix rounds without a clear cause: stop, write a FAIL report with analysis, and wait for direction. No blind guessing.
- A FAILED module is not merged, and no module may depend on it.

---

## 5. Test strategy by layer

| Layer | Suggested tool | Required for |
|---|---|---|
| Backend unit tests | `cargo test` | Every logic function, validation, permission check |
| API / contract tests | HTTP smoke tests against a real DB (to be written — see reports/00-backend-audit.md F2) | Every endpoint: correct status codes, JSON shape, role-based permissions |
| Frontend unit tests | Vitest | Utility functions, state logic |
| Component tests | Vitest + Testing Library | Components render correct data and empty/error/loading states |
| Figma comparison | Screenshots compared with Figma frames | Every screen, laptop and phone |
| End-to-end tests | Playwright | Main flows for all 4 roles (Phase 5) |
| Performance | Page load timing for chapter reader and home; bundle-size report (chapter page first-party JS < 50 KB gzipped) | Phase 5 milestone; bundle size on every frontend PR |
| Security | Review of permissions, input, tokens, CSRF | Every endpoint that writes data |

Test rules:
- Every module has at least: 1 happy-path test, 1 edge-case test (empty data / limits), and 1 error test (wrong permission / not found) where applicable.
- Tests must be re-runnable with a single command, written in the report.
- Do not mock what can be tested for real (especially the database and permissions).

---

## 6. Reports and status tracking

### `MODULES.md` — overall status table
| ID | Module | Depends on | Status | Report |
|---|---|---|---|---|
| BE-001 | … | — | TODO / IN PROGRESS / PASS / FAIL | reports/BE-001.md |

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
- A status in `MODULES.md` changes to PASS only once the report file exists.
- A false report (marking pass without testing) is the most serious agent error.

---

## 7. Git / GitHub rules

- One branch per module: `module/<id>-<short-name>` (e.g. `module/fe-021-cover-card`).
- A commit contains only that module's changes + tests + report.
- Commit message: `<ID>: <short description>` (e.g. `FE-021: CoverCard matching Figma`).
- Merge into the main branch only when: tests are green, the report is written, and the merge gate is approved.
- Never commit secrets; never hardcode domains/IPs/keys — configure via environment variables.

---

## 8. Roles and responsibilities

| Role | Responsibilities |
|---|---|
| Owner | Approves gates, settles product/design decisions, decides when specs conflict |
| Coordinator agent (Muse) | Splits modules, assigns work as goal + constraints, checks reports, summarizes status; does not code a module it has assigned |
| Executor agent | Takes one module, follows the loop in section 4 exactly, reports honestly, stops at the right time |

How to assign work to an executor agent (do not hand over the solution):
> **Goal:** what the module must achieve. **Problem:** the architectural/technical difficulty to solve. **Non-negotiable constraints:** spec, Figma, required tests, file scope. The agent works out the approach itself.

---

## 9. Next steps (awaiting approval)

1. Owner approves/adjusts this workflow.
2. ✅ v1 backend located in `backend/`; architecture-level audit in `reports/00-backend-audit.md`.
3. Phase 0 (remaining): code-level review by area, then owner approves the keep/fix/add/drop list.
4. Phase 1: design the remaining Figma screens (story detail, chapter reader, Author Studio, moderation, admin dashboard).
5. Only after 0 and 1 are done: split into modules and request approval to start coding.
