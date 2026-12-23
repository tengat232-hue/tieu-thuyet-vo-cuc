# IC-4 — Checkpoint: 1,000 beacons → 60 s flush → exact deduplicated counts

- Layer: e2e
- Depends on: IC-1, M0-31
- Status: approved (owner, by merging the M0 spec set)
- Size check: `e2e/ic4/` only

## Goal
This checkpoint proves read counting end to end over HTTP with realistic duplication, across a flush boundary and a restart (ADR-011).

## Context pack
- `docs/DECISIONS.md` ADR-011
- `docs/INTEGRATION.md` §9

## Interfaces you can use
- `just up` + `vocuc serve` with `VOCUC_STATS_FLUSH_SECS=2` (M0-03 / M0-31)
- `POST /api/v1/reads`; tables `stats.chapter_stats_daily` and `stats.story_stats_daily`; seed small

## What to provide
- `e2e/ic4/reads.test.ts`:
  - generate 1,000 beacons from 300 simulated devices (distinct `vc_dev` cookies, 3 IP prefixes via `X-Real-IP` from the trusted proxy address) over 20 chapters, with 40% duplicates;
  - compute the expected unique (device, prefix, chapter) count locally;
  - send them concurrently (50 at a time);
  - wait for one flush and assert the database sums equal the expected value;
  - send the same 1,000 again and assert there is no change after the next flush;
  - restart `serve` mid-way through a third batch with SIGTERM and assert the shutdown flush lost nothing that had been accepted.

## File scope
`e2e/ic4/**`

## Acceptance criteria
1. The DB counts exactly equal the expected unique reads.
2. Re-sending identical beacons adds 0.
3. A graceful restart loses no accepted read.
4. `story_stats_daily` sums equal `chapter_stats_daily` sums per story.

## Pinned by the acceptance pack
- The pack starts `vocuc serve` itself, on its own database with the small seed, and needs `e2e/vitest.config.ts` from IC-1. It starts no worker and creates no partitions: `serve` does (M0-31).
- 1,000 beacons carry exactly 600 identities (device, /24 network, chapter). The 400 repeats come from other addresses in the same network.
- The stop is sent after 500 accepted beacons, with 50 connections open. The process exits with 0. Every beacon answered with 204 is stored; one whose answer was cut off may be stored, and sending the whole batch again gives the exact number.
- The final check compares every chapter, not only the total.

## Required tests
- `ic4.exact_unique_counts`
- `ic4.resend_adds_zero`
- `ic4.graceful_restart_no_loss`
- `ic4.story_chapter_sums_agree`
- Run for real: `just e2e`; paste the expected and actual numbers.

## Out of scope
- Load performance (L5 in M0-24).

## Decisions already made
- ADR-011 (dedupe per device cookie + IP prefix for guests).
