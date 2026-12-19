# IC-2 — Checkpoint: Next.js renders from the real API and serves from ISR

- Layer: e2e
- Depends on: IC-1, M0-15, M0-16
- Status: approved (owner, by merging the M0 spec set)
- Size check: `e2e/ic2/` only

## Goal
This checkpoint proves that the frontend and backend contracts fit: real API, real pages, ISR caching, no cookies forwarded, read beacon accepted.

## Context pack
- `docs/INTEGRATION.md` §8.5 (M0 screen → endpoint map), §9
- `docs/FRONTEND-ARCHITECTURE.md` §2 rows "Story detail" and "Chapter reader"

## Interfaces you can use
- `just up-full` (M0-20) or `just up` + `vocuc serve` + `next start` with `VOCUC_INTERNAL_API_URL`
- Pages `/truyen/{slug}` and `/truyen/{slug}/chuong-{n}`; API access log, which counts requests per path (enable `VOCUC_LOG_LEVEL=info`; the request log has the route template)

## What to provide
- `e2e/ic2/pages.spec.ts` (Playwright, profiles `laptop-1440` and `pixel7-chromium`):
  - seed small;
  - open 5 stories and 3 chapters each; assert the titles and the first paragraph text equal the API data (fetched directly);
  - request each page a second time and assert from the API log that the second request made **no** API call;
  - assert that no `cookie` header reached the API on server-side fetches (the API request log has the boolean `has_cookie`, M0-06);
  - scroll a chapter to 80% and assert that `POST /api/v1/reads` returned 204.

## File scope
`e2e/ic2/**`

## Acceptance criteria
1. Rendered content equals API content for all sampled pages, on both profiles.
2. Second requests are served from ISR (0 API calls).
3. No cookies are forwarded to the API by server rendering.
4. The beacon is accepted (204) from a real browser session.

## Required tests
- `ic2.story_matches_api`
- `ic2.chapter_matches_api`
- `ic2.second_request_isr`
- `ic2.no_cookie_forwarded`
- `ic2.beacon_204`
- Run for real: `just e2e`; paste the summary and the API log excerpt that shows the counts.

## Out of scope
- Revalidation after publish (IC-3).

## Decisions already made
- FRONTEND-ARCHITECTURE §3: cookies never forwarded by server fetches.
