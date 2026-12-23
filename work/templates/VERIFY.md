# Verification checklist (verifier: a different agent with a fresh context, or the owner)

Read only: `AGENTS.md`, the module's spec, the PR diff and `reports/<ID>.md`. Do not read other modules.

1. **CI** is green on the commit the report names, and that commit is the PR head.
2. **Re-run** every command in the report's Definition-of-Done table on a clean checkout. Your numbers must match the report's. Any mismatch → request changes and quote both outputs.
3. **Criteria coverage:** every acceptance criterion in the spec has a test that really asserts it. Open each named test; a test that cannot fail does not count.
4. **Tests first:** the failing-run evidence is plausible (the same test names fail before the code).
5. **Run for real:** repeat the spec's "run for real" check yourself and compare the output.
6. **Scope:** the diff touches only the spec's File scope, plus tests, the report and one new file `work/done/<ID>.md`.
7. **Interface section** is exact (signatures match the code) and the line in `work/done/<ID>.md` is correct.
8. **Rules:** no secrets, no hard-coded domains/IPs/keys, no ADR contradicted, no weakened or skipped tests (`#[ignore]`, `.skip`, `todo!()` in tests).

Write the verdict as a PR review: `VERIFIED` (all 8 pass) or `CHANGES REQUESTED` with the failing items. Only after `VERIFIED` may the owner merge.
