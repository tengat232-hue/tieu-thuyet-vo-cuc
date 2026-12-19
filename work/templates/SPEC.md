# <ID> — <title>

- Layer: be | fe | ops | load
- Depends on: <IDs, or —>
- Status: draft | approved (by owner, <date>)
- Size check: pass criteria fit in ≤ 5 lines; ≤ 6 non-test files; one crate or one frontend folder (docs/WORKFLOW.md §3)

## Goal
One or two sentences: what exists after this module that did not exist before, and why.

## Context pack (the ONLY things the agent reads besides this spec)
Keep it minimal: name sections, not whole documents. Target under ~15 KB in total.
- `docs/<FILE>.md` §<n> — <why it is needed>
- `<path/to/file>` — <why>

## Interfaces you can use (copied from docs/INTEGRATION.md §5–8 or finished modules' reports, so the agent opens no finished code)
```
<exact signatures, endpoints, events, config variables provided by dependencies>
```

## What to provide (rows of docs/INTEGRATION.md this module implements; becomes the report's Interface section)
Include: facade functions, events emitted (with golden file path), events consumed (handler must be idempotent), endpoints, error codes, cache tags.
```
<public functions/types, endpoint, event, config variable, CLI command this module adds>
```

## File scope (only these paths may change, plus tests and reports/<ID>.md)
- `<path>`

## Acceptance criteria (each must map to at least one test)
1. …
2. …

## Required tests
- Unit: …
- Integration (real PostgreSQL): …
- Run for real: <exact manual or scripted check and its expected output>

## Spec-specific checks (Definition of Done item 7)
- e.g. performance budget, security checklist rows (SECURITY.md), migration up/down, bundle size

## Out of scope
- <things the agent must not do, even if they look related>

## Decisions already made (do not reopen)
- <ADR numbers and one-line summary>
