# IC-3 — Checkpoint: publish → event → revalidate → warm → new chapter visible, one render

- Layer: e2e
- Depends on: IC-2, M0-10, M0-17, M0-18
- Status: approved (owner, by merging the M0 spec set)
- Size check: `e2e/ic3/` only

## Goal
This checkpoint proves the most important cross-module flow of the architecture (ARCHITECTURE §6.1 rule 3) end to end, through every channel: CLI, transaction, outbox event, worker, port, Next.js route, ISR and warm-up.

## Context pack
- `docs/INTEGRATION.md` §6.2 row `catalog.chapter_published.v1`, §8.4, §9
- `docs/ARCHITECTURE.md` §6.1 rule 3

## Interfaces you can use
- `just up-full` (all services including the worker), with `VOCUC_REVALIDATE_URL` pointing to the web container and `VOCUC_WARM_BASE_URL` to the web or nginx address.
- `vocuc publish --story <slug> --title <t> --file <path>` (M0-10).
- The web container log: the chapter page logs one JSON line `render chapter` with `chapterId` per server render (M0-16).

## What to provide
- `e2e/ic3/publish.spec.ts`:
  1. load story page S and the current last chapter (both cached);
  2. run `vocuc publish` for S;
  3. poll the jobs table until `catalog.revalidate_pages` has finished (≤ 10 s);
  4. assert that the story page now lists the new chapter and that the new chapter page returns 200;
  5. count server renders of the new chapter from the web log: **exactly 1**, done by the warm-up;
  6. fire 200 concurrent requests at the new chapter and assert still exactly 1 render;
  7. assert that the previous last chapter's "next" link now points to the new chapter (tag `story-chapters`).

## File scope
`e2e/ic3/**`

## Acceptance criteria
1. The new chapter is visible on the story page within 10 s of publishing, without restarting anything.
2. Exactly one server render of the new chapter, even under 200 concurrent requests.
3. The previous chapter's next link is updated.
4. The jobs table shows the handler finished, with no dead jobs.

## Required tests
- `ic3.visible_within_10s`
- `ic3.single_render_after_warm`
- `ic3.single_render_under_200_concurrent`
- `ic3.prev_chapter_next_link_updated`
- `ic3.no_dead_jobs`
- Run for real: `just e2e`; paste the timeline (publish time → job done → page visible) and the render count.

## Out of scope
- nginx and the CDN (covered by M0-21 and the load test L4).

## Decisions already made
- ARCHITECTURE §6.1 rule 3 order; INTEGRATION §6 (at-least-once, idempotent handler).
