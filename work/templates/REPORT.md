# <ID> — <title>

- Status: PASS | FAIL | BLOCKED: <reason>
- Agent: <name / model>
- Date: <yyyy-mm-dd>
- Branch / commit: `module/<id>-<name>` @ `<sha>` — CI run: <link>

## Summary
2–4 bullets: what was built, within the spec's scope.

## Interface (the only section future agents read — keep it exact)
```
<public functions/types with signatures, endpoints with request/response shape,
 events with payload, config variables, CLI commands, files other modules may import>
```

## Acceptance criteria → tests
| # | Criterion (short) | Test name(s) | Result |
|---|---|---|---|
| 1 | | | pass |

## Definition of Done (AGENTS.md §5) — paste real output
| # | Check | Command (one line) | Result |
|---|---|---|---|
| 1 | Tests failed first | `<cmd>` | `<n failed>` before code |
| 2 | Criteria mapped | table above | all mapped |
| 3 | Module tests | `<cmd>` | `<n>/<n> passed` |
| 4 | Full regression | `<cmd>` | `<n>/<n> passed` |
| 5 | Static checks + contract drift | `<cmd>` | clean / no diff |
| 6 | Run for real | `<cmd>` | `<observed output, trimmed>` |
| 7 | Spec-specific checks | `<cmd>` | |
| 8 | Commands via `just` recipes | `just test` / `just check` | same recipes as CI |
| 9 | Scope | `git diff --stat origin/main` | `<paste>` |
| 10 | CI green | <link> | green @ `<sha>` |

## Out-of-scope findings
- (noticed, not fixed; empty if none)

## Remaining risks
- (empty if none)
