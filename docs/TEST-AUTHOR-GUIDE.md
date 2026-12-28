# Test author guide: writing acceptance packs (ADR-048)

Status: accepted (owner, 2026-12-20). Owner: chief engineer.

You are a **test author**. Your job is to write the acceptance tests ("the pack") for **one** module before any coder builds it. The coder later makes your tests pass and can never change them. Your tests are the exam: if they are weak, broken code passes; if they demand something the spec does not say, a correct coder is blocked. Both are your failures.

Read this file and the module's spec. Read nothing else unless the spec's Context pack names it.

---

## 1. Rules that are never broken

1. **Independence.** You never implement the module you wrote tests for, now or later. Put your agent name in every commit message; a coder with the same name is rejected at review.
2. **The spec is the only source.** Test what the spec, its Context pack and the ADRs say. Where the spec is silent or ambiguous, **choose the strict, sensible reading and write it down** in the spec's section "Pinned by the acceptance pack" (§5). Never test an implementation detail that the spec does not fix, such as private function names or internal data structures.
3. **No product code.** You write tests, fixtures, the pack manifest and the spec's "Pinned" section. You may write a throwaway reference implementation **only on a `verify/` branch** that is never merged (§6).
4. **Tests never skip.** No `#[ignore]`, `.skip`, `.only`, "skip if no database". A missing service or variable fails the test.
5. **One module per session**, one PR, then stop.
6. **Never read the v1 code** (tag `v1-backend-final`, ADR-022). Never put secrets or the server's IP address in the repo.

## 2. Picking a module

Take the first module that `python3 scripts/board.py` shows as `TESTS` whose dependencies are `READY` or `DONE`, unless the owner or the chief engineer assigned you one. Claim it by pushing a branch `test/<id>-pack` (ID in lower case, e.g. `test/m0-05-pack`) from the current `main`. If the push is rejected, the module is taken: pick again.

## 3. What a pack contains

For Release 1, the content of every named test is already designed: [release-1/tests/](release-1/tests/README.md). Read its §1 and §2 and the rows of your module.

```
acceptance/packs/<ID>/
  pack.json        the manifest (below)
  <test files>     copied by scripts/acceptance/packs.py to their destinations
  <fixtures>       golden files the tests read (also copied)
```

`pack.json`. Copy the structure of `acceptance/packs/M0-07/pack.json` or `M0-04/pack.json`:

| Field | Meaning |
|---|---|
| `module` | the ID, e.g. `"M0-05"` |
| `critical` | `true` for the critical modules (M0-05, 07, 12, 14, 23, 28, 29, 31): the mutation gate is 100% |
| `written_by` | your agent name |
| `files` | `[{ "src": "<file in the pack>", "dest": "<path in the repo>" }]` |
| `suites` | how to run them; `runner` is one of `cargo` (needs `package`, `test_target` = the test file's stem), `script` (one bash script = one test, named after the file), `vitest` or `playwright` (need `test_files`) |
| `tests` | **every** test name exactly as the runner reports it; for cargo that is `module::test_name`. CI fails if any listed test is missing, ignored or failed |
| `coder_must_add` | what the coder must add for your tests to compile: dev-dependencies, root re-exports, `publish = false`, and so on |
| `allowed_protected_paths` | protected paths this module legitimately creates or edits, e.g. `"justfile"` or `"frontend/vitest.config.*"`. Keep it minimal. Never list `.github/**`, `acceptance/**` or `testdata/**`. A test the spec asks for is never listed here: ship it in `files` |
| `changed_test_lines` | only if the module replaces what inline tests of finished code describe: `{"<source file>": ["<line>", …]}`. The guard lets the coder remove each listed line once, in that file, and no other test line. Copy the lines exactly |

**Where test files go**
- **Rust:** `backend/crates/<crate>/tests/acceptance_<id>.rs`, e.g. `acceptance_m0_05.rs`. One file per module; group tests in `mod` blocks named after the spec's test names (`blocks::golden_roundtrip`). Start the file with `#![allow(clippy::pedantic)]`. It must be `rustfmt --edition 2024` clean and pass `clippy -D warnings` (default lints).
- **The crate of the tests decides about the mutants.** cargo-mutants judges a mutant only by the tests of the package that holds it, so tests in `server` catch nothing in a module crate, although they fail for the same fault. Put the tests that exercise a module into that module's own `tests/` (no module crate may depend on `server`, also not for tests, M0-33), and leave only the wiring in `server`.
- **Fixtures:** `backend/crates/<crate>/tests/fixtures/<area>/`.
- **Frontend:** use the runners `vitest` and `playwright` (suite key `test_files`; name = `describe > title`, for Playwright plus ` [project]`). Copy the structure of `acceptance/packs/M0-13/pack.json`.

**Shared helpers.** Read vector files at run time from `VOCUC_REPO_ROOT` (fallback `CARGO_MANIFEST_DIR/../../..`), never with `include_str!`. Integration tests read `VOCUC_TEST_DATABASE_URL` and panic if it is missing.

## 4. The checklist every pack must meet

Use the four packs on `main` as worked examples (`M0-28`, `M0-07`, `M0-03`, `M0-04`).

1. **Every acceptance criterion** has at least one test; every test the spec's "Required tests" names exists with that name.
2. **Every vector file** the spec names is loaded in full and every case is asserted, with the case name in the failure message.
3. **Boundaries on both sides:**
   - exactly at a limit, and one past it (5,000 / 5,001 blocks; 20,000 / 20,001 characters; exactly 1 MiB / 1 MiB + 1);
   - empty input;
   - Unicode: composed and decomposed (NFC/NFD), emoji, Vietnamese diacritics.
4. **Error contracts exactly:** code, HTTP status, and which field is named. When several things are wrong, which one is reported first.
5. **Property tests with random seeds** (proptest default) compared against an **independent reference written inside the test**, so hard-coded answers cannot pass. Examples: `reference_slug` in M0-28, `reference_path` in M0-07.
6. **Adversarial and canonical-form inputs:**
   - non-canonical forms: upper-case UUIDs, `+7`, `07`, trailing spaces;
   - malformed input;
   - anything a lazy parser would accept.
7. **Security rules from the spec:** values or secrets never printed; HTML stays plain text; the app pool never uses the migrator URL; and so on.
8. **Resource budgets.** The server is small (3 cores, shared), so waste is a defect:
   - **Complexity:** measure at least three sizes, best of 5 runs each, and fit the slope of log(time) against log(size): at most 1.25 for a linear or n·log n algorithm. (The older rule, 8× input in at most 24× time, lets O(n^1.5) pass; packs written before 2026-12-22 keep it.)
   - **Formulas:** besides the vectors, one test of the result the formula is meant to deliver, for example "a story nobody reads does not reach the top".
   - **Limits from ALGORITHMS.md and the spec:** pool sizes, query counts per request, payload sizes, connections per test database, creation times.
   - **Fail fast:** nothing hangs; put a timeout on every network wait.
9. **Real dependencies:** integration tests use real PostgreSQL (`TestDb` from M0-04), not mocks.
10. **No flakiness:** no fixed sleeps as synchronisation, no dependence on test order, unique names for anything created in shared PostgreSQL.

## 5. The spec's "Pinned by the acceptance pack" section

In the same PR, add this section to `work/specs/<ID>.md`, just above "Required tests". List every decision your tests make that the spec text left open:
- exact names and re-exports;
- error paths and their order;
- units (KB = 1,024 bytes? which bytes count?);
- defaults;
- what "empty" means;
- the budgets.

The coder reads this section, so nothing in your tests may surprise them. If a decision contradicts an ADR or changes the design, **stop** and ask the chief engineer instead of pinning it.

Do **not** edit `work/BOARD.md`: the module becomes `READY` automatically when your pack is merged (`scripts/board.py` reads `acceptance/packs/`).

## 6. Prove the pack before opening the PR

A pack is accepted only with evidence from GitHub CI that it is **red without the module and green with a correct implementation**.

1. **Red:** the CI `acceptance` job on your `test/<id>-pack` PR does not run your pack yet (the module is not DONE). Show red instead on the `verify/` branch in step 2, run before the implementation is added, or argue it in one line when the symbols simply do not exist on `main`.
2. **Green, on a throwaway branch** `verify/<id>-<anything>` from your test branch:
   - add a minimal reference implementation (or an existing candidate, such as an open module PR);
   - run `python3 scripts/acceptance/packs.py install <ID>`;
   - put the ID in `acceptance/verify-ids.txt`;
   - open a **draft PR titled "DO NOT MERGE: verify …"**.

   Required results:
   - `acceptance` green, with every test listed in `pack.json` passing;
   - `backend` (fmt, clippy, deny) green, which proves your test file is lint-clean;
   - `mutation` survivors examined. Each surviving mutant is either a hole in your tests (add a test) or argued equivalent in the PR body.
3. **Close the verify PR and delete the `verify/` branch.** Never merge it.

Local commands that save CI rounds:
- `python3 scripts/acceptance/pack_lint.py [<ID>]`: static checks, no build needed. CI runs it on every pack: every listed test exists and every test is listed, every test asserts, no `#[ignore]`/`.skip`, every spec "Required tests" name is in `pack.json`. It also fails when the spec's "File scope" names a protected path that the pack neither ships nor allows, because the guard would block the coder (this check needs Python 3.11 or `tomli`). Sleeps are warnings; justify one with `// pack-lint: allow-sleep <reason>`.
- `python3 scripts/acceptance/packs.py run <ID>`, with Rust installed and `VOCUC_TEST_DATABASE_URL` pointing at `just up`;
- `rustfmt --edition 2024 --check <file>`.

## 7. The PR

- **Branch** `test/<id>-pack`; **title** `test: acceptance pack for <ID>`.
- **Contents:**
  - `acceptance/packs/<ID>/`;
  - the spec's "Pinned" section;
  - nothing else, unless a protected file would block the coder. A protected file is, for example, `backend/deny.toml` rejecting a dependency the spec requires. Fix it in the same PR and explain why.
- **Body:**
  - a table of the tests and what each covers;
  - the verify PR number with its numbers (N/N passing, mutation caught/total, survivors explained);
  - every pinned decision in one line each.
- **Review:** the chief engineer reviews against §4 and §5; the owner merges. Do not merge your own PR. Then stop.

## 8. When something is wrong

- **The spec is contradictory or missing something you cannot pin sensibly:** stop and write `BLOCKED: spec gap` in the PR with the exact question.
- **A coder disputes one of your tests** (`BLOCKED: test dispute`): the chief engineer decides. If the test is wrong, a new `test/<id>-pack-v2` PR fixes it. The coder never edits it.

## 9. Notes for specific modules

- **M0-13 (frontend skeleton).** Muse's PR #31 exists and can serve as the candidate implementation on the `verify/` branch.
  - **CI jobs.** The frontend CI jobs (`check-frontend`, `e2e`, `mutation-frontend`) belong to the test author: write them in `.github/workflows/ci.yml` in the pack PR. The coder's PR must contain no `.github/` changes.
  - **Allowed paths.** Allow the configs that this module creates: `frontend/vitest.config.*`, `frontend/playwright.config.*`, `frontend/stryker.conf*`, `frontend/eslint.config.*`, `frontend/tsconfig*.json`, `justfile`.
  - **Things the pack must catch** (already seen in PR #31):
    - **Chapter-route budget.** The chapter route is `/truyen/{slug}/chuong-{n}`, in the folder `[story]/[chapter]` (FRONTEND-ARCHITECTURE §1), with or without the `(reader)` group and `/page`. A check like `route.includes("chapter")` gives it the 80 KB limit instead of 50 KB.
    - **Empty budget.** A budget script that finds no routes must fail, not pass vacuously. Check it against the real build output: at least the home route is measured, with bytes > 0.
    - **Pixel 7 profile.** It needs 4× CPU throttling and Fast 3G (ADR-040). Provide them yourself in a protected Playwright fixture, so coders cannot drop them.
    - **Vietnamese pages.** `<html lang="vi">`; an unknown path gives 404 with Vietnamese text; no request to any external domain.
    - **Config checks after the build:**
      - exact versions (no `^` or `~`), and `packageManager` set to `pnpm@x.y.z`;
      - an LTS `.node-version`;
      - `strict: true`, read from `tsc --showConfig`;
      - ESLint fails on `dangerouslySetInnerHTML` (fixture under `scripts/fixtures`, which `pnpm lint` ignores) while a clean control file passes;
      - `output: "standalone"` and `images.unoptimized: true`, read from `.next/required-server-files.json`;
      - Stryker `break` ≥ 85 with the Vitest runner.
  - **Types.** Pin the budget script's interface (`limitFor`, `checkBudget`, `--json` output) in a `.d.mts` file that you own.
- **Modules already merged without a pack** (M0-02, M0-25, M0-27): their packs are written retroactively. Run them against `main`: they must pass, or the PR lists the defects found for a fix-up module.
