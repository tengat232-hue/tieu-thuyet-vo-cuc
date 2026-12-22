# Coder Agent Guide — Tiểu Thuyết Vô Cực v2

Status: proposed by the chief engineer (Claude), 2026-12-20. **No coder starts until the owner approves this file.**

**Who this is for.** Any AI coding agent with a fresh context: "the coder" (for example Muse), working in `tengat232-hue/tieu-thuyet-vo-cuc`. The coder **implements**; it does not design. The architecture, algorithms, mathematics and module specs were written by the chief engineer and approved by the owner. If anything you need is not written down, you stop and report. You do not decide it.

**What this file replaces.** This is the single file a coder must read. It contains the session protocol, the board snapshot, how specs work, the report and verification templates, and the tooling rules. It agrees with `AGENTS.md`; where it is more detailed (capability classes, connector mode, M0-01 amendments), this file applies.

**Order of authority** when two sources disagree:
1. the owner's written instruction;
2. an accepted ADR in `docs/DECISIONS.md`;
3. the module's spec, `work/specs/<ID>.md`, plus the amendments in §12 of this file;
4. this guide;
5. any other doc.

If two of these really conflict, that is a `BLOCKED: spec gap`. Do not pick one yourself.

**Language.** Code, comments, commit messages, PR texts and reports are in **English**. Website UI text is in **Vietnamese with correct diacritics** ("Đọc tiếp", never "Doc tiep"). All text is NFC-normalised UTF-8.

Contents:
1. Capability classes and evidence modes
2. The five-step session
3. Context budget
4. Picking and claiming a module
5. Building: tests first, real database, property tests
6. Definition of Done
7. Reporting (template inline)
8. Verification (template inline)
9. When you cannot finish
10. Fixed rules
11. The module board
12. Modules that need real git, and the M0-01 review
13. How to read (and write) a module spec
14. UI modules: extra rules

---

## 1. Capability classes and evidence modes

Agents differ in what they can do. Find your class **before** picking a module, write it in your report, and pick only modules your class can finish (§11, column "Class").

| Class | Can do | Typical agent |
|---|---|---|
| **A: shell + git** | clone, run commands, Docker, `git mv`, tags, push | Claude Code on the owner's machine |
| **B: connector + sandbox** | create branches, create or update files, open PRs; run code in a private sandbox, but no git push, tags or bulk renames | a connector agent with a code interpreter |
| **C: connector only** | create branches, create or update files, delete single files, open PRs; cannot execute anything | a connector agent without execution |

**Evidence rules.** Evidence must always be real output, never a description of output.

| Evidence needed | Class A | Class B | Class C |
|---|---|---|---|
| Tests failed before the code | paste the local run summary | local sandbox run, **plus** the CI run on the tests-only commit | **the CI run on the tests-only commit** (link + pasted failing test names) |
| Tests and checks pass | local run + CI | sandbox + CI | CI run on the report commit |
| Run for real | local stack, pasted output | the spec's script run in CI | the spec's script run in CI |
| Screenshots (UI) | Playwright locally | Playwright CI artifacts | Playwright CI artifacts (links) |

**CI is the executor of last resort.** GitHub Actions runs on every push to a PR, drafts included. A class C agent therefore works in two pushes:
1. **Tests only:** push the tests and open the draft PR. CI must go **red** with exactly the new test names failing. Copy the run URL and the failing names.
2. **Code:** push the implementation. CI must go **green**. Copy the run URL.

If CI does not yet run your module's tests, your class cannot produce evidence. Before M0-02 / M0-13 / M0-25 add the `just test` CI jobs, this applies to every module. Stop with `BLOCKED: no executor for <check>`; do not report PASS.

**Operations only class A can do** (a connector cannot do them correctly):
- moving or renaming files while keeping history;
- creating or moving tags;
- deleting more than about 10 files;
- rebasing or resolving conflicts across many files;
- running Docker or anything on the owner's server.

A spec that needs one of these says so ("Class: A"). If you are B or C and reach such a step, stop and hand over with the exact commands (§12 shows how).

---

## 2. The five-step session

```
1. ORIENT  read this guide's §11 board snapshot, run python3 scripts/board.py --next (live
           status), and open work/done/<ID>.md of each "Depends on" ID. Nothing else.
2. PICK    take ONE module by the rules of §4 and claim it atomically.
3. FOCUS   read work/specs/<ID>.md, the amendments for that ID in §12 (if any), and ONLY the
           files and doc sections in the spec's "Context pack".
4. BUILD   tests first, seen failing → code → every Definition-of-Done check (§6).
5. REPORT  write reports/<ID>.md (template §7), add work/done/<ID>.md in the same PR,
           mark the PR ready, and STOP.
```

**One session = one module.** Never start a second module in the same session, even if you have context left.

---

## 3. Context budget

Spend all your tokens on your one module.

| You may read | You never read |
|---|---|
| this guide; `work/BOARD.md`; the `work/done/` files of your dependencies | the rest of `work/done/` |
| your spec `work/specs/<ID>.md` | other specs |
| the files and **sections** in your spec's Context pack | doc sections not in your Context pack |
| the **Interface** section of a dependency's report, only if your spec names it | the rest of other modules' reports; other open PRs |
| source files inside your File scope | finished modules' source code ("to understand the system") |
| the output of your own commands and CI runs | `legacy/` and the v1 code in `backend/` (until M0-01 is finished); git history of finished modules |
| the one prototype file your spec names | the other `prototypes/*.html` (100–250 KB each) |

Rules:
- Your spec already contains, **copied in**, the signatures, endpoints, events and decisions of the modules you use. Trust them.
- Search (grep) only inside your File scope and your Context pack.
- If something you truly need is missing, **do not explore**. Stop with `BLOCKED: spec gap — <exactly what>`.

---

## 4. Picking and claiming a module

**Gates first.** Check the gates in §11 (live state: `work/BOARD.md`). Product code needs gate (d) "start coding". Server work needs the owner's written go-ahead for that module.

**Pick** the **first row, top to bottom, in the §11 table** that meets all of:
1. `python3 scripts/board.py` shows it `READY`;
2. every ID in "Depends on" is `DONE` **on `main`** (`work/done/<ID>.md` exists). Never build on a dependency's unmerged branch: the guard rejects the PR;
3. your class is allowed by the "Class" column;
4. it is not claimed: no branch named `module/<id>-*` exists on GitHub (ID in lower case, e.g. `module/m0-25-*`).

If the owner assigned you a module, take that one after checking 1–4. If nothing qualifies, report "nothing available" and stop.

**Claim atomically.** The branch is the lock. Use the **canonical branch name** from §11 (column "Branch"), so that two agents racing for the same module try to create the same branch and the second one fails.

*Class A:*
```bash
git fetch origin main && git switch -c module/<id>-<name> origin/main
git commit --allow-empty -m "<ID>: claim by <agent> at $(date -u +%FT%TZ)"
git push origin HEAD:refs/heads/module/<id>-<name>      # rejected → already claimed → pick again
gh pr create --draft --title "<ID>: <title>" --body "Claimed by <agent>. Spec: work/specs/<ID>.md"
```

*Class B/C (connector):*
1. Create the branch `module/<id>-<name>` from the current `main`. If creation fails because it exists, the module is claimed: pick again.
2. Make the claim commit: create `reports/<ID>.md` containing only `Claimed by <agent> at <UTC time>`. It is unique because it holds your name and the time.
3. Open a **draft** PR `<ID>: <title>` with the body `Claimed by <agent>. Spec: work/specs/<ID>.md`.

**Never:**
- force-push to a shared branch;
- push to another agent's branch;
- delete a branch you did not create.

A claim with no commits and no PR activity for 72 hours may be released only by the owner or the chief engineer.

**Branch lifecycle (owner decision, 2026-12-20).**
- **Module branches are kept forever.** After the PR is merged, `module/<id>-<name>` stays on GitHub as a read-only record of exactly what was built, together with `reports/<ID>.md` and the module's `work/done/<ID>.md`. Nobody deletes it, and nobody pushes to it again.
- **Updates never reuse an old branch.** A merged branch is frozen at its merge point, while `main` keeps moving (shared files, OpenAPI, migrations). Changing a finished module works like this:
  1. The chief engineer writes a small **change spec** with its own ID (for example `M0-12a`, or a Release 1 ID such as `ST-04`). It names the module being changed, what changes and why, and the tests that prove it.
  2. The coder claims it on a **new branch from the current `main`**, using the original name plus a version suffix: `module/m0-12-stats-core-v2`, then `-v3`, and so on. Creating that branch is the atomic claim, exactly as above.
  3. Everything else is unchanged: tests first, Definition of Done, report `reports/<change ID>.md`, a new `work/done/<change ID>.md`, verification, and the owner merges.
- **Claiming still works:** a module with a `work/done/` file is never picked again, so its kept branch blocks nothing, and every update has a new branch name.

---

## 5. Building: tests first, real database, property tests

**Order (no exceptions):**
1. **Install the acceptance pack** the chief engineer wrote (ADR-048): `python3 scripts/acceptance/packs.py install <ID>`, and commit the files exactly as installed. Add the dev-dependencies listed under `coder_must_add` in `acceptance/packs/<ID>/pack.json`. You may add tests of your own for anything the pack does not cover.
2. Run `python3 scripts/acceptance/packs.py run <ID>` and **see it fail** for the right reason: assertion failures or missing symbols, not a broken build in unrelated code. Keep the evidence (§1).
   - **Never** edit, skip, rename or delete an acceptance test or an existing test.
   - CI installs the pack from `main` over your copy, and the `guard` check (run from `main`) fails on any change to protected paths or any escape hatch.
   - If a pack test looks wrong, stop: `BLOCKED: test dispute`.
3. Write the code, the minimum that satisfies the spec.
4. Run the full Definition of Done (§6).

**Test rules:**
- **Every acceptance criterion maps to at least one named test.** Cover the happy path, edge cases (empty, limits, boundaries such as 16:59 vs 17:00 UTC) and error cases (wrong permission, not found, invalid input) where they apply.
- **Integration tests use a real PostgreSQL 18** through `platform::TestDb` (template databases; from M0-04 on), never mocks or SQLite. Outside the database, ports may use the provided fakes (`FakeRevalidator`, `FixedClock`, …). Your own module's logic is never mocked.
- **Deterministic:** fixed clocks (`FixedClock`), fixed id generators, seeded RNGs. A test that is sometimes green does not count.
- **Never weaken a test to make it pass.** No `#[ignore]`, `.skip`, `todo!()` in tests, lowered thresholds or deleted assertions. If the test is right and the code cannot meet it, that is a FAIL report.

**Property tests (mathematics from `docs/ALGORITHMS-MATH.md`).** Some modules must prove a mathematical property. They are named in the spec and listed below. Rules:
- Rust uses `proptest`; TypeScript uses `fast-check`.
- At least 256 cases (1,000 for counting and idempotence properties), with a **fixed seed** written in the report (`proptest::test_runner::Config::rng_seed`, fast-check `seed`).
- Compare against a **simple reference model**, for example a plain `HashMap` count or a naive sum. Do not re-implement the code under test.
- Numerical comparisons state their tolerance, taken from the doc (for example relative error < 10⁻⁹ for the log-sum-exp).
- Keep failures reproducible: commit proptest's regression files (`proptest-regressions/`).

| Property (ALGORITHMS-MATH §) | Test name | Module |
|---|---|---|
| Full-jitter back-off bounds and mean (§11) | `jobs::backoff_full_jitter_bounds` | M0-05 |
| Exactly-once counts under redelivery (§6) | `flush::idempotent_under_redelivery` | M0-12 |
| Handler effect once under crash (§6) | `events::handler_effect_once_under_crash` | M0-29 |
| Content stored with lz4; table of contents is index-only (ALGORITHMS §4–5) | `migration::content_uses_lz4`, `toc::index_only_scan` | M0-26 |
| Compressed HIT passthrough; refresh replaces; 404 replaces hidden page (§1, §11) | `compressed_hit_passthrough`, `refresh_replaces_cached`, `hidden_page_replaced_by_404`, `one_copy_per_page`, `refresh_listener_network_only` | M0-21 |
| p95 order-statistic interval; minimum sample size; open model (§14) | `verdict.p95_interval_matches_reference`, `verdict.too_few_samples_fails`, `scenarios.open_model_for_spike_and_beacons` | M0-23 |
| NFC equivalence (ALGORITHMS §3) | `text::nfc_nfd_equal` | M0-28 |
| Later (Release 1 specs will name them) | `hot::order_invariant_without_events`, `hot::lse_matches_naive_sum`, `hot::chapter_spam_bounded`, `bayes::shrinks_small_samples`, `wilson::*`, `progress::merge_is_semilattice`, `recs::*`, `search::one_typo_found`, `ratelimit::gcra_equals_token_bucket`, `anomaly::poisson_false_alarm_rate`, `forecast::linear_growth_exact`, and the media tests of `docs/MEDIA.md` §13 | E1–E15 |

**Shared test vectors (ADR-047, `docs/TESTING.md` §2).** For critical behaviour, exact inputs and expected outputs are fixed in `testdata/vectors/*.json`, generated by the chief engineer's reference model.
- If your spec names a vector file, write a `vectors::*` test that loads **every** case and reports failures by case name.
- Never edit, skip or filter vectors: `testdata/` is outside every File scope.
- If your code and a vector disagree and the spec seems to side with your code, stop with `BLOCKED: vector dispute — <file>#<case>`.

**Mutation testing (ADR-047, `docs/TESTING.md` §3).** CI mutates the code your PR changed (`cargo-mutants`, StrykerJS) and fails if your tests let mutants survive.
- **Critical modules:** 100% of non-equivalent mutants killed; each survivor needs a one-line argument that it is equivalent.
- **Other product code:** a score of at least 85%.
- Write tests that would catch a wrong `<`, a wrong constant or a missing statement: assert exact values, not just "no error".

**Commands.** Use the root `justfile` recipes, the same ones CI runs (ADR-037):

| Recipe | Runs |
|---|---|
| `just setup` | toolchains and dependencies |
| `just up` / `just down` | local PostgreSQL 18 and Mailpit |
| `just test` | all unit and integration tests |
| `just check` | format, lint, type check, audit, contract drift |
| `just e2e` | Playwright |

Before M0-25 creates the `justfile`, use the commands your spec gives.

---

## 6. Definition of Done

A module is **PASS** only if **every** item is true **and evidenced** as §1 requires. Otherwise it is FAIL or BLOCKED.

> **Reporting PASS without having run the checks is the most serious error an agent can make.** A verifier re-runs everything. A false PASS is treated as a failed session, and the module is re-done by another agent.

1. **Tests first:** the tests were seen failing before the code (evidence: local run summary or the CI run of the tests-only commit).
2. **Criteria mapped:** every acceptance criterion maps to at least one named test (table in the report).
3. **Module tests pass:** unit, integration (real PostgreSQL) and property tests, with seeds reported.
4. **Full regression passes:** `just test` for the whole repository, not only your module.
5. **Static checks are clean:**
   - `just check`: rustfmt, clippy `-D warnings`, ESLint, `tsc --noEmit`, `cargo deny` / `cargo audit` / `pnpm audit`;
   - **contract drift:** the regenerated `backend/openapi.json` and TypeScript client show no diff (from M0-06 / M0-32 on).
6. **Run for real:** build what you touched, start the stack (`just up`, or `just up-full` from M0-20), exercise the feature end to end (curl, CLI or Playwright), and paste the observed output. For UI, also §14.
7. **Spec-specific checks pass:** performance budgets, security rows, migration up/down, property tests and so on.
8. **Commands go through the `just` recipes** that CI uses.
9. **Scope respected:** only files in the spec's File scope changed, plus tests, `reports/<ID>.md` and `work/done/<ID>.md`. Paste `git diff --stat origin/main`; class C pastes the PR's "Files changed" list with +/- counts.
10. **CI green** on the exact commit named in the report, and that commit is the PR head.
11. **Vectors and mutation testing:**
    - every vector file your spec names passes in full (case counts reported);
    - the CI mutation job meets the threshold: 100% of non-equivalent mutants for critical modules, at least 85% otherwise;
    - survivors and skip annotations are listed with their reasons (`docs/TESTING.md` §4);
    - not applicable to infrastructure-only modules.

**Three fix rounds without a clear cause:** stop and write a FAIL report with your analysis (what you tried, what you observed, your best hypothesis).

---

## 7. Reporting

When the Definition of Done holds, or when you stop with FAIL or BLOCKED:
1. Write `reports/<ID>.md` from the template below. Keep it short, with real numbers, and give each command as one line someone else can re-run.
2. In the **same PR**:
   - add the new file `work/done/<ID>.md` with one line, in this format (never edit `work/BOARD.md`, `work/DONE.md` or another module's file):
     `<ID> | <title> | PR #<n> | reports/<ID>.md | provides: <one-line interface summary>`
   - FAIL or BLOCKED reports do **not** add a `work/done/` file.
   - **Stay mergeable:** `git fetch origin && git merge origin/main` before marking the PR ready, and again whenever the bot comments that the PR conflicts. For a lockfile conflict, take `main`'s version (`git checkout origin/main -- <lockfile>`) and let `cargo check` / `pnpm install` add your changes back.
3. Set the PR body to the report's Summary plus the ticked Definition-of-Done list.
4. Mark the PR **ready for review** (PASS), or leave it as a draft (FAIL or BLOCKED).
5. **Stop.** You never merge your own PR.

**Report template** (copy exactly; delete nothing; write "n/a" with a reason where an item truly does not apply):

````markdown
# <ID> — <title>

- Status: PASS | FAIL | BLOCKED: <spec gap | contract | dependency <ID> | no executor for <check> | needs class A>
- Agent: <name / model> — Capability class: A | B | C
- Date: <yyyy-mm-dd>
- Branch / commit: `module/<id>-<name>` @ `<sha>`
- CI: tests-only run <link> (red) · final run <link> (green)

## Summary
2–4 bullets: what was built, within the spec's scope.

## Interface (the only section future agents read — keep it exact)
```
<public functions/types with signatures; endpoints with request/response shape;
 events with payload and golden file; config variables; CLI commands; files others may import>
```

## Tests failed first
```
<pasted summary of the failing run: the test names and the failure reason>
```

## Acceptance criteria → tests
| # | Criterion (short) | Test name(s) | Result |
|---|---|---|---|
| 1 | | | pass |

## Property tests
| Property | Test | Cases | Seed | Result |
|---|---|---|---|---|

## Vectors
| Vector file | Test | Cases passed |
|---|---|---|

## Mutation testing
| Tool | Mutants | Killed | Timeout | Survived | Unviable | Score | Artifact |
|---|---|---|---|---|---|---|---|

Survivors (each: equivalent because … / accepted because …) and skip annotations (each with its reason):

## Definition of Done — real output
| # | Check | Command (one line) | Result (pasted, trimmed) |
|---|---|---|---|
| 1 | Tests failed first | | see section above |
| 2 | Criteria mapped | table above | all mapped |
| 3 | Module tests | | `<n>/<n> passed` |
| 4 | Full regression | `just test` | `<n>/<n> passed` |
| 5 | Static checks + contract drift | `just check` | clean / no diff |
| 6 | Run for real | | `<observed output>` |
| 7 | Spec-specific checks | | |
| 8 | Commands via `just` | | same recipes as CI |
| 9 | Scope | `git diff --stat origin/main` | `<paste>` |
| 10 | CI green | <link> | green @ `<sha>` |
| 11 | Vectors + mutation score | CI `vectors`, `mutation-*` | `<cases>`; score `<x>%` (threshold `<100% critical / 85%>`) |

## Out-of-scope findings
- (noticed, not fixed; "none" if none)

## Remaining risks
- ("none" if none)
````

---

## 8. Verification

A **different** agent with a fresh context, or the owner, verifies every PR. The verifier must be able to execute: class A, or class B for modules whose checks all run in CI.

**Verify template** (post as a PR review):

````markdown
# Verification of <ID> @ <sha>

Read only: this guide, the spec, the PR diff and reports/<ID>.md.

| # | Check | Result |
|---|---|---|
| 1 | CI green on the report's commit, which is the PR head | |
| 2 | Re-ran every command of the DoD table on a clean checkout; numbers match (quote both on mismatch) | |
| 3 | Each acceptance criterion has a test that really asserts it (opened each one; a test that cannot fail does not count) | |
| 4 | Tests-first evidence is plausible (the same test names failed before the code) | |
| 5 | Repeated the spec's "run for real" check; output matches | |
| 6 | Diff only touches the File scope + tests + report + `work/done/<ID>.md` | |
| 7 | Interface section matches the code exactly; `work/done/<ID>.md` line correct | |
| 8 | No secrets, no hard-coded domains/IPs/keys, no ADR contradicted, no weakened or skipped tests | |
| 9 | Property tests use a fixed seed and a reference model; the tolerances match ALGORITHMS-MATH | |
| 10 | Every named vector file is loaded in full (no skipped or filtered cases); `testdata/` unchanged | |
| 11 | Mutation report opened; score meets the threshold; every survivor's argument holds (one unjustified survivor in a critical module → changes requested) | |

Verdict: VERIFIED | CHANGES REQUESTED (items: …)
````

Only after `VERIFIED` may the owner merge.

Merges do not deploy: the owner deploys to the test site by hand (ADR-046 amendment). An unverified merge still breaks `main` for every other agent.

---

## 9. When you cannot finish

| Situation | Status | What to do |
|---|---|---|
| Gap or contradiction in the spec | `BLOCKED: spec gap` | name exactly what is missing; PR stays a draft |
| The contract your spec gives (facade, event, API shape) is not enough | `BLOCKED: contract` | never change another module's facade or event yourself |
| A dependency behaves differently from its documented Interface | `BLOCKED: dependency <ID>` | quote the Interface line and the observed behaviour; do not patch the other module |
| A check cannot be executed by your class and CI does not run it | `BLOCKED: no executor for <check>` | never report it as passed |
| A step needs class A (history-preserving move, tag, bulk delete, server) | `BLOCKED: needs class A` | hand over with the exact commands (§12 format) |
| Tests still fail after 3 fix rounds | `FAIL` | analysis: what you tried, what you saw, your hypothesis |
| A problem outside your scope | — | list it under "Out-of-scope findings"; do not fix it |

---

## 10. Fixed rules

1. **One session, one module.** Take the first eligible row (§4). Claim with a unique commit on `module/<id>-<name>`. Never force-push a shared branch.
2. **The chief engineer's acceptance pack first,** installed unchanged and seen failing, then code (ADR-048). Never edit, skip or delete a test; add your own if you like. Integration tests run against real PostgreSQL.
3. **Before PASS:** full regression, format, lint, type check and audit all clean.
4. **Run it for real** and paste what you observed. UI modules add screenshots on phone and laptop compared with the approved prototype, axe clean, and reduced motion honoured (§14).
5. **Scope discipline.** Change only the spec's File scope, plus tests and the report. Never touch another module's tables or internals: modules connect only by **facade, event, HTTP API or port** (`docs/INTEGRATION.md` §1), and the dependency graph is enforced by Cargo and by the architecture tests (M0-33).
6. **Never contradict an ADR. Never improvise design.** For a spec gap, an insufficient contract or a dependency that behaves differently, stop with BLOCKED. Never patch another module. Never weaken a test. Three failed fix rounds → FAIL.
7. **No secrets in the repo.**
   - Configuration comes only from environment variables, documented in `deploy/env.example`.
   - Never write the server's IP address.
   - Domain names come from configuration; the only exception is the test-site files that the spec names.
8. **No server changes** (nginx, Docker daemon, systemd, kernel, other sites, `/srv`) without the owner's **explicit written approval** for that change.
9. **Language:** English for code, comments, commits and reports. Vietnamese with correct diacritics for UI text.
10. **Finish:**
    - put the report in `reports/<ID>.md`, and add `work/done/<ID>.md` in the same PR;
    - mark the PR ready;
    - a different agent or the owner verifies by re-running your commands;
    - **you never merge your own PR. Then stop.**
11. **Commits:** messages are `<ID>: <what changed>`. One module per branch and per PR. Do not touch other open PRs.
12. **The v1 code** is reference only (ADR-022). Never read it, never copy from it.

---

## 11. The module board

**Source of truth.**
- **Live status:** `python3 scripts/board.py`, computed from `acceptance/packs/` (READY) and `work/done/` (DONE). If it differs from the snapshot below, it wins for status.
- **This snapshot** is authoritative for the **order, dependencies, capability class and branch names**.
- **Since ADR-048,** a module is claimable only when its acceptance pack is on `main`; until then `scripts/board.py` shows it as `TESTS`, whatever the snapshot says.

### 11.1 Project state (2026-12-20)

- **Design:** complete and approved. Architecture, integration contract (ADR-035), algorithms (ADR-044), media (ADR-045). Comics are Release 2 (ADR-033).
- **Milestone M0** (the walking skeleton, docs/ROADMAP.md §2): 37 modules with approved specs, including 4 integration checkpoints (IC-1…IC-4). Nothing is DONE yet. M0-01 is claimed.
- **CI/CD:** PR #17 (ADR-046) adds `ci.yml`, `release.yml` and the pull-based deploy agent. Deploys are manual since 2026-12-20 (ADR-046 amendment): merging does not deploy.
- **Release 1** (16 epics E1–E16) is split into modules after IC-3 passes (ADR-043). There is nothing to claim there yet.

### 11.2 Owner approval gates

| Gate | State |
|---|---|
| (a) agent protocol | approved 2026-12-19 |
| (c) M0 module list | approved 2026-12-19 |
| (d) start coding | approved 2026-12-19, for M0 modules with approved specs |
| integration contract (ADR-035) | approved 2026-12-19 |
| **this guide** (`docs/CODER-AGENT-GUIDE.md`) and its spec amendments (§12) | **pending: no coder starts before approval** |
| server change for M0-22 (nginx block, containers, env on the test site) | not given; the owner approves when M0-22 starts |
| M0-24 load-test run window + GitHub secret `TEST_SITE_BASIC_AUTH` | not given |
| branch protection on `main` (once M0-02's CI job exists) | not given |
| any other server change | never without the owner's explicit written approval |

### 11.3 Open modules in priority order

- **Class:** `A` = needs shell + git (+ server for M0-22/24). `any` = class A, B or C. B and C only when CI executes every check of the module (§1, §12.3).
- **Branch:** the canonical name used for the atomic claim (§4).

| # | ID | Title | Layer | Depends on | Class | Branch | Status |
|---|---|---|---|---|---|---|---|
| 1 | M0-01 | Repository layout; v1 code moved to `legacy/` | ops | — | A | `module/m0-01-layout` | CLAIMED by Muse, draft PR #16; finishing needs class A (§12.2) |
| 2 | M0-25 | Local dev stack (`compose.dev.yml`, PostgreSQL 18, Mailpit) + `justfile` command contract | ops | M0-01 | any | `module/m0-25-dev-stack` | READY |
| 3 | M0-02 | Rust workspace, toolchain, backend CI, kernel ids/time/errors | be | M0-01, M0-25 | any | `module/m0-02-workspace` | READY |
| 4 | M0-27 | Kernel: Actor, Capability, Ctx, pagination | be | M0-02 | any | `module/m0-27-kernel-actor` | READY |
| 5 | M0-28 | Kernel: Vietnamese text/slugs, CacheTag, Event trait | be | M0-02 | any | `module/m0-28-kernel-text` | READY |
| 6 | M0-07 | Kernel: BlockDocument + validation | be | M0-02 | any | `module/m0-07-kernel-blocks` | READY |
| 7 | M0-03 | platform: config from env + telemetry | be | M0-02 | any | `module/m0-03-config` | READY |
| 8 | M0-04 | platform: DB pool, migrations, schema per module, test databases | be | M0-03, M0-25 | any | `module/m0-04-db` | READY |
| 9 | M0-05 | platform: job queue, worker loop, scheduler | be | M0-04 | any | `module/m0-05-jobs` | READY |
| 10 | M0-29 | platform: events fan-out, ModuleDef, AppState | be | M0-05, M0-27, M0-28 | any | `module/m0-29-events` | READY |
| 11 | M0-30 | platform: PageRevalidator port + Next.js adapter + fake | be | M0-03, M0-28 | any | `module/m0-30-revalidator` | READY |
| 12 | M0-06 | server: `vocuc` binary, middleware, health/ready, OpenAPI | be | M0-04, M0-05, M0-29 | any | `module/m0-06-server` | READY |
| 13 | M0-26 | catalog: M0 schema, repositories, read facades | be | M0-29, M0-07 | any | `module/m0-26-catalog-schema` | READY |
| 14 | M0-08 | `GET /api/v1/stories/{slug}` | be | M0-06, M0-26 | any | `module/m0-08-api-story` | READY |
| 15 | M0-09 | `GET /api/v1/stories/{slug}/chapters/{number}` | be | M0-08 | any | `module/m0-09-api-chapter` | READY |
| 16 | M0-10 | `vocuc publish` + event `catalog.chapter_published.v1` | be | M0-26, M0-06 | any | `module/m0-10-publish` | READY |
| 17 | M0-11 | `vocuc seed --test-data` (500 × 100) | be | M0-26, M0-28 | any | `module/m0-11-seed` | READY |
| 18 | M0-12 | stats: schema, aggregator, 60 s flush, partitions | be | M0-26, M0-05 | any | `module/m0-12-stats-core` | READY |
| 19 | M0-31 | `POST /api/v1/reads` + device key + flush timer | be | M0-12, M0-06 | any | `module/m0-31-reads` | READY |
| 20 | M0-18 | catalog handler `revalidate_pages` (revalidate → warm) | be | M0-10, M0-30 | any | `module/m0-18-revalidate-job` | READY |
| 21 | M0-33 | Architecture tests (graph, public surface, schema ownership) | be | M0-26, M0-12 | any | `module/m0-33-archtest` | READY |
| 22 | M0-13 | Next.js skeleton, tooling, frontend CI | fe | M0-01, M0-25 | any | `module/m0-13-next-skeleton` | READY |
| 23 | M0-32 | API client, generated types, cache tags, error codes | fe | M0-13, M0-09 | any | `module/m0-32-api-client` | READY |
| 24 | M0-14 | Chapter block renderer | fe | M0-32 | any | `module/m0-14-renderer` | READY |
| 25 | M0-15 | Story page (ISR) | fe | M0-17, M0-32 | any | `module/m0-15-story-page` | READY |
| 26 | M0-16 | Chapter page (on-demand ISR) + read beacon | fe | M0-14, M0-15, M0-31, M0-32 | any | `module/m0-16-chapter-page` | READY |
| 27 | M0-17 | Revalidation route `POST /api/revalidate` | fe | M0-32 | any | `module/m0-17-revalidate-route` | READY |
| 28 | M0-19 | Container images (arm64) + release workflow | ops | M0-06, M0-13 | any | `module/m0-19-images` | READY |
| 29 | M0-20 | Compose stack: limits, health checks, log rotation | ops | M0-19 | any | `module/m0-20-compose` | READY |
| 30 | M0-21 | nginx server block for the test site (repo file, container-tested) | ops | M0-20 | any | `module/m0-21-nginx` | READY |
| 31 | IC-1 | Checkpoint: seeded data through the API matches OpenAPI | e2e | M0-08, M0-09, M0-11 | any | `module/ic-1-ic1-api` | READY |
| 32 | IC-2 | Checkpoint: Next.js renders from the API, served from ISR | e2e | IC-1, M0-15, M0-16 | any | `module/ic-2-ic2-render` | READY |
| 33 | IC-3 | Checkpoint: publish → revalidate → warm → visible, one render | e2e | IC-2, M0-10, M0-17, M0-18, M0-21 | any | `module/ic-3-ic3-publish` | READY |
| 34 | IC-4 | Checkpoint: 1,000 beacons → exact deduplicated counts | e2e | M0-31 | any | `module/ic-4-ic4-beacons` | READY |
| 35 | M0-22 | Deploy to the test site | ops | M0-20, M0-21, M0-11 | A | `module/m0-22-deploy` | READY; execution needs the owner's go-ahead (server change) |
| 36 | M0-23 | k6 scripts for L1–L6 | load | M0-16 | any | `module/m0-23-k6` | READY |
| 37 | M0-24 | Run L1–L6 from outside the VPS; M0 report | load | M0-22, M0-23, IC-3, IC-4 | A | `module/m0-24-load-run` | READY; needs owner go-ahead for the run window + GitHub secret |

**Ready to start in parallel once M0-01 is DONE:**
- M0-25, then M0-02 (backend chain);
- M0-13 (frontend chain, after M0-25).

### 11.4 How finished modules are recorded

The PR that completes a module adds one new file, `work/done/<ID>.md`, holding one line. Nobody edits a shared status file, so two module PRs never conflict over status:

```
<ID> | <title> | PR #<n> | reports/<ID>.md | provides: <one-line summary of the interface>
```

Example:

```
M0-04 | platform: DB pool, migrations, test databases | PR #31 | reports/M0-04.md | provides: Db::connect, with_tx, migrate, TestDb (template DBs <300 ms), schema-per-module migration 0001
```

Merging that PR is what makes the module DONE. Later agents read only that file and, if their spec names it, the report's **Interface** section.

---

## 12. Modules that need real git, and the M0-01 review

### 12.1 Handover format for class-A steps

When a B or C agent reaches a step only class A can do, it writes in its report, under `## Handover (class A)`:
- the branch;
- the exact commands, copy-pasteable, run from the repository root;
- the expected output of each verification command;
- what is already done.

The finisher (class A, assigned by the owner) runs them on the **same branch**, appends `## Finished by <agent>` with the real output, and the normal verification follows.

Modules with inherent class-A steps in M0:

| Module | Class-A step |
|---|---|
| M0-01 | tag; bulk delete of the v1 tree |
| M0-22 | changes on the server, with the owner's go-ahead |
| M0-24 | load runs, server metrics, owner's run window |

Release 1 specs will mark their class in the same way.

### 12.2 M0-01 review (draft PR #16, by Muse)

**What was done well.**
- The layout check script was written before the change.
- The placeholders, `.gitignore` and `.editorconfig` were added.
- 66 v1 files were copied byte-for-byte to `legacy/v1-backend/` without being read.
- The handover commands were written down honestly, and the PR stayed a draft.

**Verified by the chief engineer:**
- Copying first and deleting the originals in a later commit **does keep `git log --follow` history**: rename/copy detection finds the identical source. Muse's approach therefore satisfies criterion 1 once the deletion lands.
- Criterion 5 is judged on the whole PR diff (`git diff -M100% --stat origin/main`), where the files show as renames.

**Defects found, which this guide fixes as binding amendments to `work/specs/M0-01.md`:**

| # | Defect | Why it matters | Amendment |
|---|---|---|---|
| 1 | `.gitignore` has `.env*` with an exception only for `deploy/env.example` | M0-25 commits `.env.dev.example` and M0-20 commits `.env.full.example`; both would be silently ignored, so those modules would fail | add the line `!.env*.example` after `.env*`; criterion 4 also checks `git check-ignore .env.dev.example` → not ignored |
| 2 | `scripts/check-layout.sh` asserts that `backend/`, `frontend/` and `deploy/` contain **only** the placeholders, forever | it breaks as soon as M0-02 adds the Cargo workspace or M0-13 the Next app, and immediately once PR #17 adds `deploy/compose.yml`, `deploy/agent/` and `deploy/placeholder/` | two modes. `--initial` (run once in the M0-01 report) checks that `backend/` and `frontend/` hold only `README.md`, and that `deploy/` holds at least `README.md` + `env.example`. The default mode checks only invariants that stay true: the folders exist, `legacy/v1-backend/` exists, the `.gitignore` rules incl. the example exception, `.editorconfig` exists. |
| 3 | Criterion 3 counted `deploy/` as placeholders only | ADR-046 files now live in `deploy/` | criterion 3 applies strictly to `backend/` and `frontend/`; `deploy/` must contain `README.md` and `env.example` and may contain ADR-046 files |

**Status:** the claim stays with the branch `module/m0-01-layout`. The owner assigns a class-A finisher; I can be that finisher if the owner asks. The finisher runs:

```bash
git fetch origin --tags
git switch module/m0-01-layout && git pull --ff-only
git merge --no-edit origin/main                  # bring in later main (e.g. ADR-046 files); resolve README.md if it conflicts

# Amendment 1: keep *.example env files tracked
sed -i 's/^\.env\*$/.env*\n!.env*.example/' .gitignore

# Amendment 2: edit scripts/check-layout.sh to the two modes described above (--initial | default)

# Remove the v1 tree from backend/, keeping the placeholder README (class-A step: bulk delete)
git ls-files backend | grep -vx 'backend/README.md' | xargs git rm -q
git commit -am "M0-01: remove v1 tree from backend/ (kept in legacy/v1-backend); env examples tracked; layout check modes"

# Verify (expected output in comments)
scripts/check-layout.sh --initial                 # layout ok
scripts/check-layout.sh                           # layout ok
git check-ignore -v .env .env.local               # both ignored by .env*
git check-ignore .env.dev.example deploy/env.example; echo $?   # prints nothing, then 1 (not ignored)
git log --follow --oneline -- legacy/v1-backend/Cargo.toml | wc -l   # > 1 (v1 history visible)
git diff -M100% --stat origin/main -- legacy backend | tail -1      # only renames + the README

# Tag: the parent of the first M0-01 commit (the last main commit with v1 in backend/)
FIRST=$(git rev-list --reverse --first-parent HEAD ^origin/main | head -1)
git tag -a v1-backend-final "${FIRST}^" -m "Last commit with the v1 backend in backend/ (M0-01)"
git push origin module/m0-01-layout && git push origin v1-backend-final
git ls-remote --tags origin v1-backend-final       # one line
```

Then the finisher:
- completes `reports/M0-01.md` with this output and the criterion-to-test table;
- adds `work/done/M0-01.md`;
- marks PR #16 ready.

A different agent verifies.

### 12.3 Amendments for CI coverage (binding; they let class B and C agents produce evidence)

| Spec | Amendment |
|---|---|
| M0-02 | The CI job `check-backend` runs with a `postgres:18` service container and exports `VOCUC_TEST_DATABASE_URL`, so every later integration test (from M0-04 on) runs in CI against a real PostgreSQL. |
| M0-25 | File scope adds `.github/workflows/ci.yml` (one new job only): job `script-tests` on `ubuntu-24.04-arm` runs every `scripts/tests/test-*.sh` (Docker is available on the runner). This executes the "run for real" scripts of M0-25, M0-20 and M0-21 in CI. |
| M0-13 | File scope adds one CI job `e2e`: runs `just e2e` and uploads Playwright results and screenshots as artifacts. Until e2e tests exist, the job skips. |
| M0-02 / M0-13 (ADR-047) | M0-02 adds the CI job `mutation-backend` and `.cargo/mutants.toml`; M0-13 adds `mutation-frontend` and `stryker.config.mjs`. Both mutate only the PR's diff, use the exclusions of `docs/TESTING.md` §3.2 and upload reports as artifacts. These amendments are already written into those spec files. |
| All specs | A "Run for real" check that is a manual step must also exist as a script under `scripts/tests/` or a Playwright test, so CI executes it. Exceptions: M0-22 and M0-24 (server, class A). |

These amendments are now folded into the spec files (`work/specs/M0-01.md`, `M0-02.md`, `M0-13.md`, `M0-25.md`). Where the guide and a spec file differ, the spec file is the current text.

---

## 13. How to read (and write) a module spec

Every spec in `work/specs/<ID>.md` has the sections below, in this order. **A coder needs nothing beyond its spec, its Context pack and this guide.** If one of these sections is missing or ambiguous in your spec, that is a `BLOCKED: spec gap`.

| Section | What it gives you | How to use it |
|---|---|---|
| Header | layer, `Depends on`, approval status, **size check** (≤ 6 non-test files, one crate or one frontend folder, ≤ 5 lines of pass criteria: one session) | if the work clearly exceeds the size check, report `BLOCKED: spec gap (too large)` |
| Goal | what exists afterwards that did not exist before, and why | your one-sentence target |
| Context pack | exact doc **sections** and files, under ~15 KB in total | the only documents you open |
| Interfaces you can use | signatures, endpoints, events and config of dependencies, **copied in** | use exactly these; never open the dependency's code |
| What to provide | exact files, function signatures, types, endpoints, events (with golden files), error codes, config variables, CLI commands | becomes your report's Interface section, verbatim where possible |
| File scope | the only paths you may change (plus tests and your report) | your `git diff --stat` must stay inside it |
| Acceptance criteria | numbered, testable statements | each maps to ≥ 1 named test |
| Required tests | named unit, integration, property tests; the "run for real" check | write them **first** |
| Spec-specific checks | budgets, security rows, migration up/down, benchmarks | Definition of Done item 7 |
| Out of scope | tempting things you must not do | do not do them, even if trivial |
| Decisions already made | ADR references | do not reopen; contradicting one = BLOCKED |
| Class (new) | A, or any | your capability must match (§1) |

**Spec template** (for whoever writes the Release 1 specs; coders do not write specs unless assigned):

````markdown
# <ID> — <title>

- Layer: be | fe | ops | load | e2e
- Depends on: <IDs, or —>
- Class: A | any        (A if the module needs history-preserving moves, tags, bulk deletes, Docker on the server or server access)
- Status: draft | approved (by owner, <date>)
- Size check: ≤ 6 non-test files; one crate or one frontend folder; pass criteria fit in ≤ 5 lines

## Goal
## Context pack (the ONLY things the agent reads besides this spec; name sections, < ~15 KB)
## Interfaces you can use (copied from docs/INTEGRATION.md or dependencies' report Interface sections)
```
<exact signatures / endpoints / events / config>
```
## What to provide
```
<files, signatures, endpoints, events + golden files, error codes, config variables, CLI commands>
```
## File scope
## Acceptance criteria (each maps to ≥ 1 test)
## Required tests
- Unit: …
- Integration (real PostgreSQL via TestDb): …
- Property (ALGORITHMS-MATH §n; proptest / fast-check, fixed seed, reference model): …
- Vectors (testdata/vectors/<file>.json, loaded in full): …
- Mutation: critical (100% non-equivalent) | normal (≥ 85%) | n/a (infrastructure)
- Run for real (scripted under scripts/tests/ or Playwright, so CI runs it): <command + expected output>
## Spec-specific checks
## Out of scope
## Decisions already made (ADR numbers + one line each)
````

**Rules for spec writers:**
- copy interfaces in, rather than referencing them;
- every criterion must be testable;
- name every required test;
- cite the ALGORITHMS-MATH section for every formula, together with its property test;
- mark class A steps and give their exact git commands;
- keep the module within one session.

---

## 14. UI modules: extra rules

The approved design is `docs/DESIGN-DIRECTION.md` (owner-approved 2026-12-19). Your spec names the **one** prototype file in `prototypes/` that your screen must match.

**Tokens:**
- colours: paper `#F3EFE6`, ink `#14181B`, teal `#0B5A68`, gold `#B98A2E` / `#8A6D1F` (text-safe), navy `#0B2230`;
- type: **Noto Serif Display** (display, ADR-028), Be Vietnam Pro (UI and body), IBM Plex Mono (metadata);
- fonts are self-hosted, subset to Latin + Vietnamese;
- motion uses `cubic-bezier(0.22, 1, 0.36, 1)`.

Use the production tokens from E13 once they exist. Never invent new colours or fonts.

**Every UI module also proves the following, with evidence:**
1. **Screenshots** from Playwright on phone (390 px, `iphone13-webkit`) and laptop (1440 px), placed side by side with the same view of the prototype. List each visible difference and say whether the spec allows it.
2. **axe:** no serious or critical violations (WCAG 2.2 AA, ADR-040).
3. **Reduced motion:** with `prefers-reduced-motion: reduce`, there is no orbit, parallax or count-up animation, and content is fully visible. A screenshot or test proves it.
4. **Vietnamese text:** correct diacritics, NFC, nothing clipped. Test with the longest realistic string in your screen.
5. **Budgets** from the spec and FRONTEND-PLAN: JS per route, LCP and CLS on the throttled `pixel7-chromium` profile. No third-party requests (ADR-042).
6. **Server components by default;** chapter text is never hydrated. Client islands only where the spec says.

---

*End of guide. If something you need is not here, not in your spec and not in its Context pack, the answer is: stop and report `BLOCKED` with the exact gap.*
