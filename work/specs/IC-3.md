# IC-3 — Checkpoint: publish → event → revalidate → warm → new chapter visible, one render

- Layer: e2e
- Depends on: IC-2, M0-05a, M0-10, M0-17, M0-18, M0-21
- Status: approved (owner, by merging the M0 spec set)
- Size check: the pack holds every test; the module installs it, runs it and fixes nothing

## Goal
This checkpoint proves the most important cross-module flow of the architecture (ARCHITECTURE §6.1 rule 3) end to end, through every channel: CLI, transaction, outbox event, worker, port, Next.js route, ISR, warm-up and the nginx page cache.

## Context pack
- `docs/INTEGRATION.md` §6.2 row `catalog.chapter_published.v1`, §8.4, §9
- `docs/ARCHITECTURE.md` §6.1 rule 3
- `docs/ALGORITHMS-MATH.md` §1 (cache classes, staleness, takedowns)

## Interfaces you can use
- `just up-full` (all services including the worker), with `VOCUC_REVALIDATE_URL` pointing to the web container.
- The nginx container of M0-21 (its acceptance pack shows how to start it) in front of that stack. `VOCUC_WARM_BASE_URL` points to its **refresh listener**. Every page request in this checkpoint goes through its **public listener**, as a reader's would.
- `vocuc publish --story <slug> --title <t> --file <path>` (M0-10).
- The web container log: the chapter page logs one JSON line `render chapter` with `chapterId` per server render (M0-16).

## What to provide
- Nothing but the installed pack and the report. A failing checkpoint is reported against the module that causes it (`BLOCKED: dependency <ID>`), never patched here.
- What the pack does, `frontend/e2e-stack/ic3.test.ts` (Vitest, no browser):
  1. load story page S and the current last chapter twice, with `Accept-Encoding: gzip` and without it, until `X-Cache-Status` is `HIT`;
  2. request the next chapter **before it exists**, twice, and assert 404; then run `vocuc publish` for S;
  3. poll the jobs table until `catalog.revalidate_pages` has finished (≤ 10 s);
  4. assert that the story page now lists the new chapter and that the new chapter page returns 200;
  5. count server renders of the new chapter from the web log: **exactly 1**, done by the warm-up;
  6. fire 200 concurrent requests at the new chapter and assert still exactly 1 render;
  7. assert that the previous last chapter's "next" link now points to the new chapter, for both kinds of client and without waiting for the 1 h TTL;
  8. publish a second chapter and repeat steps 3, 4 and 7. The first refresh alone does not reveal a stale second copy (M0-21, "One copy per page");
  9. set the newest chapter's `state` to `hidden` in SQL, enqueue the same event envelope again, wait for the job, and assert that its page returns 404 to both kinds of client;
  10. **an old story is not rendered again.** On a seeded story with 100 chapters, request every chapter page once, publish one chapter, wait for the job, then request all 101 pages again. Count the `render chapter` lines since the publish: **at most 3** (the new chapter and its published neighbours). Send these requests **directly to the web container**, not through nginx: a `HIT` in nginx would hide the renders this step looks for.

## File scope
`frontend/e2e-stack/**`

## Acceptance criteria
1. The new chapter is visible on the story page within 10 s of publishing, without restarting anything, and its own page returns 200 although it was requested and answered 404 before the publish.
2. Exactly one server render of the new chapter, even under 200 concurrent requests.
3. The previous chapter's next link is updated within 10 s, as seen through nginx, after the first and after the second publish.
4. The jobs table shows the handler finished, with no dead jobs.
5. A hidden chapter returns 404 through nginx within 10 s of its job being enqueued.
6. One publish in a 100-chapter story causes at most 3 chapter-page renders, even when every chapter is requested again.

## Required tests
- `ic3.visible_within_10s`
- `ic3.early_404_replaced`
- `ic3.single_render_after_warm`
- `ic3.single_render_under_200_concurrent`
- `ic3.prev_chapter_next_link_updated`
- `ic3.second_publish_updates_both_clients`
- `ic3.hidden_chapter_gone_through_nginx`
- `ic3.publish_keeps_other_chapters_cached`
- `ic3.no_dead_jobs`
- Run for real: `python3 scripts/acceptance/packs.py run IC-3`; paste the timeline (publish time → job done → page visible) and the render count.

## Out of scope
- The CDN (Release 1); load (L4 in M0-24).

## Decisions already made
- ARCHITECTURE §6.1 rule 3 order; INTEGRATION §6 (at-least-once, idempotent handler).
