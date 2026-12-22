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

## Pinned by the acceptance pack
- **Runner & CI integration:** `acceptance/packs/IC-1/api.test.ts` installs to `e2e/ic1/api.test.ts` and runs under Vitest in Node via `frontend`'s already-installed Vitest (`--config ../e2e/vitest.config.ts ../e2e/ic1/api.test.ts`), so CI's `acceptance` job runs it directly with PostgreSQL and `vocuc` without editing `.github/`. The coder adds `e2e/vitest.config.ts`, `e2e/package.json`, `e2e/README.md`, and adds `just e2e-ic` (runs `e2e/ic*/` unconditionally) and updates `just e2e` to run `e2e/ic*/` when `VOCUC_TEST_DATABASE_URL` is set so the Playwright-only CI job stays green (`allowed_protected_paths: ["justfile"]`).
- **Isolation & cleanup:** Creates a fresh temporary PostgreSQL database (`vocuc_ic1_<hex>`) via `psql` against `VOCUC_TEST_DATABASE_URL`, runs `vocuc migrate` and `vocuc seed --test-data --stories 20 --chapters 5 --seed 7` in a temp dir, spawns `vocuc serve` on an ephemeral `127.0.0.1` port, waits up to `15 s` for `/ready == 200`, and cleans up the process, database, and temp dir in `afterAll`.
- **Self-contained OpenAPI 3.1 validation:** Validates all 20 story responses and all 100 chapter responses (`120` total) against `backend/openapi.json` (`$ref`, `type` including union arrays, `required`, `properties`, `items`, `minimum`, RFC 3339 `date-time`, and `uuid`), plus `Cache-Control` (`s-maxage=60` on 200, `s-maxage=30` on 404).
- **Chains & error envelopes:** Walks `next` (`1→5`) and `prev` (`5→1`) for all 20 stories with cycle detection; checks `404` (`catalog.story_not_found`, `catalog.chapter_not_found`), `422` (`catalog.bad_chapter_number` for `0`, `abc`, `-1`, `100001` with `fields.number`, and `catalog.bad_slug` for `BAD_SLUG` with `fields.slug`), and `error.requestId === x-request-id` for both caller-supplied and auto-generated IDs.
- **Test names:** Uses Vitest `describe("ic1")` + `it("<name>")` (`ic1 > all_stories_schema_valid`, etc.), matching the repo's frontend pack naming convention (`M0-14`, `M0-17`, `M0-32`).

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
