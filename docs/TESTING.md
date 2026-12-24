# Testing strategy: test sets, shared test vectors, mutation testing

Status: accepted (owner, 2026-12-20; ADR-047). Owner: chief engineer. Coders read the sections their spec names, plus the summary in `docs/CODER-AGENT-GUIDE.md` §5.

**Why.** Every module has a named test set in its spec, but a name and an intent still let the coder choose the inputs. A weak test can pass whatever the code does. Two mechanisms close that gap:
1. **Shared test vectors** (§2): exact inputs and expected outputs written by the chief engineer, so the critical behaviour is fixed by data, not by the coder's choice.
2. **Mutation testing** (§3): CI makes small deliberate bugs in the new code and fails the module if its tests do not catch them, so a weak test is detected by a machine, not by hope.

**Who writes the tests (ADR-048).** The chief engineer writes every module's acceptance tests as a protected pack in `acceptance/packs/<ID>/`, before the module is `READY`. The coder makes them pass, may add tests, and can never change them: CI installs the pack from `main`, checks that every named test ran and passed, and a guard that runs from `main` (`workflow_run`) rejects any loosening. See `acceptance/README.md`.

Contents:
1. Test layers
2. Shared test vectors
3. Mutation testing
4. What a module must show

## 1. Test layers (what exists for every module)

| Layer | Where defined | Runs in |
|---|---|---|
| **Acceptance packs (chief engineer, protected)** | `acceptance/packs/<ID>/` (ADR-048) | CI `acceptance` (strict: every named test must report ok) |
| Coder's own extra tests | the coder, in addition to the pack | `just test` (CI `check-backend`, `check-frontend`) |
| Integration tests on a real PostgreSQL 18 | the specs (TestDb, M0-04) | CI with a `postgres:18` service |
| Property tests (proptest / fast-check, random seeds, the failing seed is printed; reference model) | specs + ALGORITHMS-MATH | `just test` |
| **Shared test vectors** | `testdata/vectors/*.json` (§2) | `just test` (each consumer has a `vectors::*` test) |
| **Mutation testing** of the changed code | §3 | CI `mutation-backend`, `mutation-frontend` |
| Run-for-real scripts | specs, under `scripts/tests/` or Playwright | CI `script-tests`, `e2e` |
| Integration checkpoints IC-1…IC-4 | `work/specs/IC-*.md` | `just e2e` |
| Load tests L1–L6 | M0-23, M0-24 | outside the VPS (owner window) |

## 2. Shared test vectors

### 2.1 What they are

Exact input → expected output cases for the behaviours where a mistake is costly and easy to hide:

| File | Behaviour | Consumer (test name) |
|---|---|---|
| `text.normalize_vi.json` | Vietnamese normalisation (NFC, đ→d, tone and vowel marks removed, lowercase, whitespace) | M0-28 `text::vectors_normalize_vi` |
| `text.slugify.json` | slugs (incl. emoji, digits, 80-char cut) | M0-28 `text::vectors_slugify` |
| `text.char_len.json` | length in Unicode scalars after NFC | M0-28 `text::vectors_char_len` |
| `kernel.cache_tag.json` | valid and invalid cache tags | M0-28 `cache_tag::vectors` |
| `kernel.event_kind.json` | event kind format | M0-28 `event::vectors_kind` |
| `blocks.validate.json` | chapter document validation, with the exact error path | M0-07 `blocks::vectors_validate` |
| `blocks.word_count.json` | word count | M0-07 `blocks::vectors_word_count` |
| `blocks.from_plain_text.json` | plain text → paragraphs | M0-07 `blocks::vectors_from_plain_text` |
| `render.split_marks.json` | bold and italic segments, code-point offsets | M0-14 `splitMarks vectors` |
| `stats.vietnam_day.json` | the Vietnam day boundary (17:00 UTC) | M0-12 `aggregator::vectors_vietnam_day` |
| `stats.dedupe_scenario.json` | exact read counting across flush windows, day change, unknown chapters | M0-12 `flush::vectors_dedupe_scenario` (TestDb) |
| `stats.viewer_key.json` | viewer key bytes (SHA-256, IP prefix rules) | M0-31 `viewer::vectors` |
| `jobs.backoff_cap.json` | retry back-off caps | M0-05 `jobs::vectors_backoff_cap` |
| `load.percentile_interval.json` | p95 confidence-interval ranks | M0-23 `verdict.vectors_percentile_interval` |
| `math.release1.json` | Wilson, Bayesian mean and empirical-Bayes C, hot log-sums, chapter-spam bound, GCRA, trigram threshold, LLR, Anscombe, LSH probability, pHash rate | Release 1 specs (E1, E6, E7, E9, E11) |

### 2.2 Rules

1. **Single source of truth.** `testdata/vectors/generate.py` is the **reference model**: plain, readable Python using only the standard library. It writes every JSON file.
   - CI job `vectors` re-runs it and fails on any diff, so a vector cannot be hand-edited or drift from the reference.
   - Only the chief engineer changes the generator, through a reviewed PR.
2. **Coders never edit vectors.** `testdata/` is outside every module's File scope.
   - A consumer test loads **every** case of its file and reports failures by case name.
   - Skipping or filtering cases is forbidden.
3. **Disagreement is a stop, not a fix.** If the code disagrees with a vector and the spec seems to agree with the code, report `BLOCKED: vector dispute — <file>#<case>` and quote both.
   - The chief engineer corrects either the vector or the spec.
   - A coder never decides which one is right.
4. **Cross-language agreement.** When Rust and TypeScript implement the same rule (for example normalisation for search in Release 1), both load the same file. The rule then cannot differ between backend and frontend.
5. **Floating point:** compare with the file's `tolerance_relative` (10⁻⁹). Integers, strings and booleans compare exactly.
6. **New critical behaviour gets vectors before its spec is approved.** The spec writer adds cases to the generator and names the consumer test in the spec.

### 2.3 Decisions the vectors pin down

These were ambiguous in prose. The vectors fix them, and the specs now cite them:
- **slugify:**
  - every run of characters outside `[a-z0-9]` becomes one `-`;
  - the result is trimmed, then truncated to 80 characters, then trimmed again.
- **normalize_vi:** trims, and collapses any whitespace run to a single space. Punctuation and emoji are kept (slugify removes them).
- **Block validation error path:**
  - the first failing field in document order;
  - for duplicate ids and overlapping same marks, it is the **later** element.
- **Offsets** in blocks and marks count **Unicode scalar values (code points)**. 😀 counts 1, not 2 as in UTF-16.
- **from_plain_text:**
  - CRLF/CR are normalised;
  - text is split on runs of whitespace-only lines;
  - the lines of a paragraph are joined with one space.
- **Viewer key:**
  - `SHA-256("guest" 0x1F device 0x1F prefix)[0..16]`, with an explicit separator so that different fields can never concatenate to the same bytes;
  - the prefix is the canonical /24 or /48 network text (RFC 5952);
  - IPv4-mapped IPv6 counts as IPv4.
- **Back-off:** `attempt` is the 1-based number of the attempt that just failed, so cap(1) = 10 s.
- **p95 interval:** outer rounding (floor, ceil), which is conservative. For n = 2,000 the ranks are 1,880 and 1,920; this corrects M0-23's earlier 1,881 and 1,919.

## 3. Mutation testing

### 3.1 Idea

A **mutant** is a copy of the code with one small change, for example:
- `<` becomes `<=`;
- `+` becomes `-`;
- a function returns `Default::default()`;
- a condition is negated;
- a statement is deleted.

The test suite **kills** a mutant if at least one test fails. A mutant that **survives** is a bug the tests would not catch.

**Mutation score** = killed / (killed + survived), counted over viable mutants: mutants that compile. Timeouts count as killed.

Why this is meaningful: most real bugs are small, and tests that detect small faults also detect most complex faults composed of them (the coupling effect). So the score is an empirical estimate of the probability that a small bug in the new code is caught.

### 3.2 Tools and scope

| Code | Tool | Command in CI |
|---|---|---|
| Rust | `cargo-mutants` | `cargo mutants --in-diff pr.diff --timeout-multiplier 3 -j 2` (`pr.diff` = `git diff origin/main...HEAD`) |
| TypeScript | StrykerJS (Vitest runner) | `stryker run --mutate <changed files>` |

- **Only the code changed by the PR is mutated** (`--in-diff`, `--mutate`). The cost then scales with the module, not with the repository.
- Rust: more than 22 mutants are divided among up to 8 machines (`--shard`). The gate judges all parts together and fails if one is missing.
- Integration tests run against the CI PostgreSQL service as usual.
- cargo-mutants runs only the tests of the crate it changes: a test in `server` does not count for code in `platform`.
- Results (`mutants.out/`, Stryker HTML report) are uploaded as CI artifacts and linked in the report.

**Excluded** (configured once in `.cargo/mutants.toml` and `stryker.config.mjs`):
- `Display` / `Debug` / `fmt` implementations;
- tracing and log statements;
- generated code (`schema.ts`, OpenAPI types);
- `main` and CLI argument wiring;
- test code.

`#[mutants::skip]` / `// Stryker disable` is allowed only with a comment giving the reason, and every use is listed in the report for the verifier.

### 3.3 Thresholds

| Module class | Required mutation score on changed code | Surviving mutants |
|---|---|---|
| **Critical**: counting, text, documents, events, jobs, viewer keys, verdicts; later auth, permissions, rankings, rate limits, media validation | **100% of non-equivalent mutants** | each survivor must be shown to be **equivalent** (behaviour cannot change), with a one-line argument, and the verifier agrees |
| Other product code | **≥ 85%** | listed in the report, with a sentence each |
| Infrastructure-only modules (scripts, compose, nginx, workflows) | not applicable; instead the pack **injects faults** (upstream down, a full disk, a killed process, a second run) and hand-made broken versions of the reference must fail (#123) | — |

M0 critical modules: M0-05, M0-07, M0-12, M0-14, M0-23, M0-28, M0-29, M0-31.

**Why 85%.** A survivor is often an equivalent mutant, for example a changed constant in a log message that escaped the exclusions. Typical well-tested code scores 80–95%. Requiring 100% everywhere would push coders into writing tests for equivalent mutants, which wastes sessions. Critical code bears the extra cost because a miss there corrupts data or counts.

### 3.4 Cost

The CI time is about T ≈ N_mutants × (t_incremental_build + t_tests) / jobs.
- A typical module changes about 10–20 functions, giving about 50–120 mutants.
- With an incremental build of about 15 s and module tests of about 5 s on 2 jobs, that is **8–20 minutes**.

The job has a 30-minute limit. If a module exceeds it, the job uses `--shard k/n` over parallel jobs. A module that needs more than 3 shards is too large for one session, which is a spec problem.

### 3.5 Nightly full run (Release 1, E1)

A scheduled workflow mutates the whole repository at night (02:00 Vietnam time) on GitHub runners. It reports the overall score and the new survivors. It does not block merges; it sends a Telegram alert (ADR-039) when the score drops by more than 2 points.

## 4. What a module must show (Definition of Done item 11)

The report contains:
- **Vectors:** the consumer tests and their case counts (for example `text::vectors_slugify 15/15`).
- **Mutation testing:**

| Tool | Mutants | Killed | Timeout | Survived | Unviable | Score | Artifact |
|---|---|---|---|---|---|---|---|

- **Survivors**, each with "equivalent because …", or "accepted (non-critical) because …".
- **Skip annotations** with their reasons.

The verifier opens the mutation report and checks every survivor's argument. One unjustified survivor in a critical module → CHANGES REQUESTED.
