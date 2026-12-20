# AGENTS.md — start here (every AI agent, every session)

Project: **Tiểu Thuyết Vô Cực v2**, a Vietnamese novel reading and publishing platform. After `git clone`, this file tells you **where the project stands, which one module to take, how to finish it and how to report**. Read this whole file (it is short); then read only what it points you to.

Language: code, comments, commits and reports in English. Website UI text in Vietnamese.

## 1. The five-step session

```
1. ORIENT   read work/BOARD.md (project state + open modules) — nothing else yet
2. PICK     choose ONE module by the rules in §3; claim it (§4)
3. FOCUS    read the module's spec work/specs/<ID>.md and ONLY the files in its "Context pack"
4. BUILD    tests first → code → run everything in the Definition of Done (§5)
5. REPORT   write reports/<ID>.md, open the PR (§6), then STOP
```

One session = one module. Never start a second module in the same session.

## 2. Context budget — spend 100% of your tokens on your one module

| Allowed to read | Never read |
|---|---|
| `AGENTS.md`, `work/BOARD.md` | `work/DONE.md`, except to look up one dependency's report link |
| your spec `work/specs/<ID>.md` | other modules' reports, except the **Interface** section of a dependency your spec names |
| files and doc sections listed in your spec's **Context pack** | `legacy/` (old v1 code), and the v1 code in `backend/` until M0-01 moves it |
| source files inside your spec's **File scope** | `docs/` sections not listed in your Context pack |
| the test output you produce | `prototypes/*.html` other than the one your spec names (each is 100–250 KB) |
| | git history of finished modules; other open PRs |

Rules:
- Your spec already contains the signatures, endpoints and decisions you need from finished modules ("Interfaces you can use"). Trust them. Do not open finished code to "understand the system".
- Search (grep) only inside your File scope and the paths in your Context pack.
- If the spec lacks information you really need, do **not** go exploring: stop and report `BLOCKED: spec gap — <what is missing>` (§7).

## 3. Picking a module

First check **Gates** in `work/BOARD.md`. If gate (d) "start coding" is not approved, you may not write product code. The only work allowed is writing a spec (turn a `TODO` module into a spec PR) or what the owner asked you for directly.

Otherwise run `python3 scripts/board.py --next`: it prints the first row, top to bottom, that meets all of:
1. Status is `READY`: the spec is approved **and** its acceptance pack `acceptance/packs/<ID>/` is on `main` (ADR-048). `TESTS` means the pack has not been written yet: do not take it as a coder. A test-author agent may take it instead, following `docs/TEST-AUTHOR-GUIDE.md`, and then never codes that module.
2. Every ID in "Depends on" is done **on `main`** (`work/done/<ID>.md` exists). Never start on top of a dependency's unmerged branch: the guard rejects the PR.
3. It is not claimed: no remote branch `module/<id>-*` exists (`git ls-remote --heads origin "module/<id>-*"`, ID in lower case).

If the owner or a coordinator assigned you a specific module, take that one, after checking 1–3.

If no module qualifies, write the spec of the first `TODO` module (branch `spec/<id>`, template `work/templates/SPEC.md`), or report "nothing available" and stop.

## 4. Claiming (atomic, no shared file is edited)

The remote branch is the lock. Branch from the current `main`, make a **unique** claim commit, and push without force:

```bash
git fetch origin main && git switch -c module/<id>-<short-name> origin/main
git commit --allow-empty -m "<ID>: claim by <agent-name> at $(date -u +%FT%TZ)"
git push origin HEAD:refs/heads/module/<id>-<short-name>   # rejected = already claimed → pick again
gh pr create --draft --title "<ID>: <title>" --body "Claimed. Spec: work/specs/<ID>.md"
```

The claim commit must be unique (it holds your name and the time), so if two agents race, the second push is rejected as non-fast-forward.

Never push to another agent's branch, never delete branches you did not create, never use `--force` on a shared branch.

**Merged module branches are kept forever** as read-only records. An update to a finished module gets its own change spec and a **new** branch from the current `main`, with a version suffix (`module/<id>-<name>-v2`, `-v3`, …). Never reuse an old branch (docs/CODER-AGENT-GUIDE.md §4). A claim with no commits for 72 h and no PR activity may be released only by the owner or the coordinator.

## 5. Definition of Done — the only way to call a module PASS

A module is PASS only if **every** item below is true, with **real output** pasted into the report. Anything less is `FAIL` or `BLOCKED`. Reporting PASS without having run the checks is the most serious error an agent can make.

1. **Acceptance pack first (ADR-048).** The chief engineer wrote the tests; you make them pass.
   - Run `python3 scripts/acceptance/packs.py install <ID>`, commit the installed files **unchanged**, run `python3 scripts/acceptance/packs.py run <ID>` and paste the failing summary. Only then write code.
   - You may add tests of your own. You may **never** edit, skip, rename or delete an acceptance test or any test that already exists on `main`. CI overwrites the pack files from `main` anyway, and the `guard` check fails the PR.
2. **Every acceptance criterion maps to at least one named test** (table in the report). Happy path, edge cases (empty, limits) and error cases (wrong permission, not found, invalid input) are covered where they apply.
3. **The module's tests pass**: unit and integration, with integration tests against a **real PostgreSQL**, not mocks.
4. **The full regression suite passes**: the whole repository's test command(s), not only yours.
5. **Static checks are clean**: format; lint (clippy `-D warnings`, ESLint); type check; `cargo deny` / `cargo audit` / `pnpm audit`. The contract drift check also passes: the regenerated `openapi.json` and TypeScript client show no diff.
6. **It has been run for real.**
   - Build the container image(s) you touched, start the local stack, exercise your feature end to end (curl, Playwright or the CLI) and paste the observed output.
   - For UI, also:
     - Playwright screenshots on phone (390 px) and laptop (1440 px), compared with the prototype the spec names;
     - axe shows no serious violations;
     - `prefers-reduced-motion` is honoured.
7. **The spec's own checks pass** (performance budgets, security checklist rows, migration up/down, and so on).
8. **Commands:** use the root `justfile` recipes (`just test`, `just check`, `just up`, `just e2e`) — the same ones CI runs (ADR-037). Before M0-25 exists, use the commands your spec gives.
9. **Scope is respected.** Only files inside the spec's File scope changed, plus tests and your report. Paste `git diff --stat origin/main`.
10. **CI is green on the PR** for the exact commit named in the report.
11. **Test vectors and mutation testing** (ADR-047, `docs/TESTING.md`):
    - every vector file named by the spec passes in full;
    - the CI mutation job meets its threshold: 100% of non-equivalent mutants for critical modules, at least 85% otherwise;
    - survivors are justified in the report.

Fixing rules: fix the code; never weaken a test to make it pass. If you believe an acceptance test is wrong, stop with `BLOCKED: test dispute` and explain why; the chief engineer fixes the pack. If the spec itself is wrong, stop and report. After 3 fix rounds without a clear cause, stop and write a FAIL report with your analysis.

## 6. Reporting and finishing

1. Write `reports/<ID>.md` from `work/templates/REPORT.md`. Keep it short, use real numbers, and give commands that each re-run in one line.
2. Fill in its **Interface** section: what you now provide (public functions and types, endpoints, events, config variables, CLI commands). This is the only part future agents will read.
3. In the same PR, add **one new file** `work/done/<ID>.md` holding one line (format in `work/DONE.md`). Never edit `work/BOARD.md`, `work/DONE.md` or another module's file: the guard rejects it. Merging the PR is what makes the module done.
4. **Stay mergeable.** Before marking the PR ready, and whenever the bot comments that it conflicts, run `git fetch origin && git merge origin/main`, resolve, re-run the checks and push. For a `Cargo.lock` or `pnpm-lock.yaml` conflict, take `main`'s version (`git checkout origin/main -- <lockfile>`) and let `cargo check` / `pnpm install` add your changes back.
5. Mark the PR ready for review. The PR body is the report's summary plus the Definition-of-Done checklist, ticked.
6. A **verifier** re-runs the report's commands with `work/templates/VERIFY.md`. The verifier is a different agent with a fresh context, or the owner. The owner merges (gate e). You never merge your own PR.
7. **Merging to `main` deploys to the test site automatically** (ADR-046): a merged change is live within about 2 minutes, so never merge something that is not verified.
7. Stop. Do not start another module.

## 7. When you cannot finish

| Situation | What to do |
|---|---|
| Gap or contradiction in the spec | report `BLOCKED: spec gap`, leave the PR as a draft, say exactly what is missing |
| The contract (facade, event, API shape) your spec gives is not enough | report `BLOCKED: contract`; never change another module's facade or event yourself (docs/INTEGRATION.md §10) |
| A dependency behaves differently from its documented Interface | report `BLOCKED: dependency <ID>`; do not patch the other module |
| Tests still fail after 3 rounds | report `FAIL` with your analysis; the PR stays a draft |
| A problem outside your scope | list it under "Out-of-scope findings"; do not fix it |
| Any change to the server (nginx, Docker daemon, kernel, other sites) | never without the owner's explicit written approval |

## 8. Fixed rules

- No secrets in the repo. All configuration comes from environment variables (`deploy/env.example` documents them). Never write the server's IP address into the repo.
- Architecture decisions live in `docs/DECISIONS.md` (ADRs). Do not contradict an ADR; if your module needs a different decision, stop and report.
- Modules connect only through the four channels in `docs/INTEGRATION.md` §1: facade, event, HTTP API, port. Never read or write another module's tables or internals.
- Commit messages: `<ID>: <what changed>`. One module per branch and per PR.
- The owner's approval gates are listed in `work/BOARD.md`. Never skip one.
- **Protected paths (ADR-048):** `acceptance/`, `testdata/`, `.github/`, `scripts/acceptance/`, `scripts/tests/`, `docs/`, `work/specs/`, `justfile`, lint/format/mutation/toolchain configuration. A module branch never changes them unless its `pack.json` lists the path. No escape hatches: `#[ignore]`, `mutants::skip`, `cfg!(test)`, `#[allow]`, `.skip/.only`, `@ts-ignore`, `eslint-disable`, `|| true`. The `guard` check enforces all of this from `main`; working around it counts as a false PASS.

## 9. Map (open only when your Context pack says so)

- `docs/ARCHITECTURE.md`: overview; quality goals in §1.1.
- Decisions and domain: `docs/DECISIONS.md`, `docs/DOMAIN.md`, `docs/DATA-MODEL.md`, `docs/API.md`.
- How modules connect (facades, events, dependency graph, cache tags): `docs/INTEGRATION.md`. Spec writers copy from it; executors read only what their spec copied.
- Implementation guides: `docs/BACKEND.md`, `docs/FRONTEND-ARCHITECTURE.md`, `docs/SECURITY.md`, `docs/DEPLOYMENT.md`.
- Planning and process: `docs/ROADMAP.md`; `docs/WORKFLOW.md` (process details for coordinators).
- Product and design: `docs/REQUIREMENTS.md`, `docs/DESIGN-DIRECTION.md`, `prototypes/`.
- Work tracking: `work/` (board, done list, specs, templates) and `reports/` (module reports).
