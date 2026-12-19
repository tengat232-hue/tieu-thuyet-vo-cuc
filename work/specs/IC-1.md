# IC-1 — Checkpoint: seeded data through the API matches the contract

- Layer: e2e
- Depends on: M0-08, M0-09, M0-11
- Status: approved (owner, by merging the M0 spec set)
- Size check: `e2e/ic1/` test files only, plus the `just e2e` recipe

## Goal
This checkpoint proves that the backend pieces work together on a real database: migrations, seed, catalog facades, HTTP, error envelope and OpenAPI (INTEGRATION §9, checkpoint IC-1).

## Context pack
- `docs/INTEGRATION.md` §9 (checkpoints table)
- `docs/API.md` §1 (envelope, cache headers)

## Interfaces you can use
- `just up`, `just db-reset`, `vocuc serve`, `vocuc seed --test-data --stories 20 --chapters 5 --seed 7` (M0-25, M0-06, M0-11)
- Endpoints `GET /api/v1/stories/{slug}` and `GET /api/v1/stories/{slug}/chapters/{n}`; `backend/openapi.json`
- `seed-manifest.json` (slugs)

## What to provide
- `e2e/ic1/api.test.ts` (Vitest in Node, or Playwright's request API, as chosen in `e2e/package.json`):
  - start from a clean DB, migrate, seed, then start `serve` on a random port;
  - for **every** seeded story: GET the story, then GET each listed chapter;
  - validate every response against `backend/openapi.json` with an OpenAPI response validator;
  - follow `prev`/`next` from chapter 1 to the last chapter and back;
  - check the 404 and 422 envelopes, including `requestId` = the `X-Request-ID` header.
- `just e2e` runs all `e2e/ic*/` suites against the current stack; `e2e/README.md` says how.

## File scope
`e2e/**` (package.json, config, `ic1/`), `justfile` (`e2e` recipe)

## Acceptance criteria
1. 20 stories × 5 chapters: 120 responses, all schema-valid.
2. `prev`/`next` chains are complete and consistent (no gaps, no cycles).
3. Unknown slug → 404 envelope; bad chapter number → 422; both with a matching request ID.
4. The suite is deterministic (same seed, same result) and runs in < 60 s.

## Required tests
- `ic1.all_stories_schema_valid`
- `ic1.all_chapters_schema_valid`
- `ic1.prev_next_chain`
- `ic1.not_found_envelope`
- `ic1.bad_number_envelope`
- `ic1.request_id_matches_header`
- Run for real: `just e2e`; paste the summary.

## Out of scope
- Frontend (IC-2).

## Decisions already made
- INTEGRATION §9: checkpoints run on the real stack, with no mocks.
