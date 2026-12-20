# Acceptance packs (ADR-048)

Every module's acceptance tests live here, written before the module is `READY`, by the chief engineer or by a test-author agent following [docs/TEST-AUTHOR-GUIDE.md](../docs/TEST-AUTHOR-GUIDE.md). A test author never implements the same module. Coders make the tests pass and **never change them**.

```
acceptance/packs/<ID>/
  pack.json                 module, critical flag, files → destinations, exact test names,
                            what the coder must add (dev-dependencies), path exceptions
  <test files>              copied to their destinations by scripts/acceptance/packs.py
  equivalent-mutants.txt    (optional) mutants the chief engineer accepted as equivalent
```

| Command | What it does |
|---|---|
| `python3 scripts/acceptance/packs.py install <ID>` | copy the pack's files to their destinations (overwrites) |
| `python3 scripts/acceptance/packs.py run <ID>…` | install, run, and fail unless **every** test in `pack.json` reports `ok` (missing, ignored or failed = fail; `--include-ignored` is always on) |
| `python3 scripts/acceptance/packs.py ids --branch <branch>` | the packs CI runs: every DONE module with a pack, plus the branch's module |

**How it is enforced**
- **CI job `acceptance`** (`.github/workflows/ci.yml`) runs `packs.py run` with the copies from `main`, on every PR and on every push to `main`.
- **CI check `guard`** (`.github/workflows/guard.yml`, triggered by `workflow_run` when `ci` starts) runs `scripts/acceptance/guard.py` as it is on `main`, so a PR cannot edit the rules that judge it. For `module/*` branches it rejects:
  - changes to protected paths;
  - edited acceptance files;
  - edited or deleted existing tests;
  - escape hatches such as `#[ignore]`, `mutants::skip`, `cfg!(test)`, `#[allow]`, `.skip`, `@ts-ignore`;
  - test-discovery and lint changes in `Cargo.toml`;
  - new build scripts;
  - product code that reads `testdata/` or `acceptance/`.
- **CI job `mutation-backend`** runs cargo-mutants with the packs installed, then `scripts/acceptance/mutation_score.py`. It requires 100% for critical modules and 85% for the rest; equivalents count only if listed in `equivalent-mutants.txt`.

**What a pack contains** (chief engineer's checklist):
1. one or more tests per acceptance criterion, using the names the spec gives;
2. every vector file the spec names, loaded in full, at run time through `VOCUC_REPO_ROOT`;
3. property tests with **random** seeds (proptest default), checked against an independent reference written in the test, so hard-coded answers cannot pass;
4. canonical-form and adversarial inputs: boundaries, empty input, Unicode NFC/NFD, malformed input;
5. **resource budgets**, because the server is small:
   - complexity ratio tests (8× input ⇒ at most 24× time);
   - SQL query counts per request;
   - payload sizes;
   - pool and memory limits from ALGORITHMS.md and the spec;
6. a check that the pack fails on `main` before the module exists and passes on a candidate implementation. The chief engineer checks this on a throwaway `verify/<id>-…` draft PR, which is closed and never merged.

**A disputed test:** the coder stops with `BLOCKED: test dispute` and explains why. The chief engineer fixes the pack in its own PR.
