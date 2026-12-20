# Done modules (archive)

Agents do **not** read this file in full. Use it only to check that a dependency ID is done and to find its report, then read only that report's **Interface** section.

A line is added by the PR that completes a module; merging that PR is what marks it done. Format, one line per module, newest last:

`<ID> | <title> | PR #<n> | reports/<ID>.md | provides: <one-line summary of the interface>`

---

M0-01 | Repository layout; v1 code moved to `legacy/` | PR #16 | reports/M0-01.md | provides: backend/ frontend/ deploy/ homes, legacy/v1-backend (history kept), tag v1-backend-final, scripts/check-layout.sh, .gitignore/.editorconfig
