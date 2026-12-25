# Test design 4: readers, numbers, moderation

Read [README.md](README.md) §1 and §2 first.

## LB-01 — Shelf, progress, bookmarks (5 tests)

| Test | Setup and steps | Must hold | Plant |
|---|---|---|---|
| `progress::merge_is_semilattice` | 6 updates from 3 devices, clocks wrong by −1 day, 0 and +1 day; all 720 orders, some sent twice, some in parallel. Guest data of 200 and 201 stories, with hidden and unknown ones | One end state for every order. A clock in the future does not win for ever: its time is cut to "now". 201: 422. Skipped stories are named. Merge twice equals once | last arrival wins; trust the time of the device |
| `bitmap::or_is_idempotent` | `mark_read` for chapters 1, 8, 9, 1,000, 20,000, each twice and by 20 connections at once; 0 and 20,001 | Byte and bit: 0/0, 0/7, 1/0, 124/7, 2499/7. The first call returns "not read before", exactly one of the 20 as well. 0 and 20,001 are refused. No other bit changes | bit order reversed; read, then write |
| `shelf::sorts_and_pages` | 2,000 entries with many equal values; three sorts; filter "kiem" for "Kiếm"; one hidden story; one with more chapters read than published | Pages equal one sort in the test. "Chương mới" is never negative. The hidden story stays without a link. Under 60 ms. Removing an entry is visible on the next request | sort after paging |
| `story_state::shape` | A guest, a new reader, a reader with everything; 1,000 chapters read | Guest 401. The same fields for both readers, with empty values. At most 3 queries. `private, no-store`. The bitmap has at most 172 characters | leave out empty fields |
| `bookmarks::limit_in_parallel` | 490 bookmarks, 20 more at the same time; the same place twice with another note; note of 200 and 201 characters; a foreign bookmark | Exactly 500. One row for the same place, with the newer note. 201: 422. Foreign: 404 | count, then insert without the lock |

## CM-01 — Comments (5 tests)

| Test | Setup and steps | Must hold | Plant |
|---|---|---|---|
| `comments::place_must_match` (Q3) | Comment on a story, chapter, paragraph; paragraph of another chapter; removed paragraph; parent from another place; reply to a reply; 0, 1, 2,000, 2,001 characters; three line breaks; HTML; hidden chapter; `lan`; flag off; the same text twice in 10 min; the 6th in a minute; the 6th in an hour of an account that is 23:59 and 24:01 h old; edit after 14:59 and 15:01 minutes | A reply to a reply hangs on the first comment. HTML comes back as the same text. Every wrong case is refused with its own code. The author badge appears only for the owner of the story, also when the client sends one | trust `parentId`; clean HTML instead of keeping it as text |
| `counts::random_walk_equals_recount` | 20 readers, 5,000 random steps in parallel: create, reply, edit, hide, restore, delete, delete the account | After every 100 steps: each counter equals a real count, for paragraph, chapter and story. No counter is negative | `+1` in one place and nothing in "restore" |
| `read::hidden_text_never_leaves` | Comments with the word `zzkhuất`: hidden by the author, by staff, deleted, with and without replies, by a deleted account. Read by guest, writer, author, `ha`, over every route, while 5 comments a second arrive | The word is nowhere in an answer, except for `ha` in the moderation details. With replies an empty shell stays. Pages have no gap and no repeat. At most 3 queries. Counts equal the lists | hide on the page only; shell with the text |
| `hide::permission_table` | Who (guest, writer, other reader, author of the story, another author, `ha`, `vy`) × state (visible, hidden by author, hidden by staff, deleted) × hide, restore, delete | Equal to the table in the test. The author cannot restore what staff has hidden. The same action twice changes nothing. Each staff action has one audit row, an author's has none | one flag `hidden` without who |
| `inbox::only_own_stories` | `chi` has 3 stories, `dung` 2; 500 comments, among them replies by `chi` | Only comments on own stories, newest first, without own ones, complete over pages; one query. After a reply the comment leaves "not answered"; when the reply is deleted, it comes back | filter by the writer |

## CM-02 — Ratings, follows, counters (6 tests)

| Test | Setup and steps | Must hold | Plant |
|---|---|---|---|
| `counters::vectors` | All `hot_log2_sum_H12` vectors in SQL; the empty sum; two events 2,000 days apart; 500 stories in one batch | Relative error under 10⁻⁹. The empty sum does not give NaN. Under 20 ms | no branch for −∞; weight added without the logarithm |
| `counters::order_independent` | 1,000 random changes in random groups and orders; two connections with the same 200 stories in opposite order, 1,000 rounds | The same row each time (sums exact, hot values within 10⁻⁹). No deadlock. A counter that would fall below 0 stays 0 and logs an `ERROR` | no sorting of the ids |
| `ratings::delta_vector` | Rate 3, change to 5, again 5, remove; two changes at once; 0, 6, 2.5; own story; `lan`; the 21st of a day | Changes (1, 3, 9), (0, 2, 16), nothing, (−1, −5, −25). The events added up equal the stored value. The rest is refused. One hot vote in total | event with the new value only |
| `follows::repeat_one_event` | Follow 100 times in parallel; follow and unfollow at the same time, 50 rounds; follow oneself as an author; the 5,001st | One row, one event. After each round the row, the counter and the events say the same. The last two are refused. Follow, unfollow, follow: one hot vote | event also for "no change" |
| `votes::repeats_and_order` | 300 events, each three times, in random order, in 5 workers | Counters equal the facts. Hot votes only for `first: true` | `once` in another transaction |
| `votes::day_of_the_event` | Events at 16:59:59Z and 17:00:00Z, handled two days later | They are counted on two different Vietnam days, not on the day of handling | `now()` in the handler |

## ST-01 — Trusted reads, rankings (5 tests)

| Test | Setup and steps | Must hold | Plant |
|---|---|---|---|
| `trusted::split_invariant` | 1,000 reads of one prefix and story in 200 random splits, some flushes in parallel. The rule at 79% and 80%, 19 s and 20 s, and at the time limit for 400 words (20 s) and 5,000 words (200 s) | Always 56.052 (f(10) = 10, f(11) = 10.953, f(100) = 33.026). A read counts only with both conditions. Displayed reads stay 1,000. Without a day key: no weight, one `WARN`, no lost read | f(δ) instead of f(c + δ) − f(c); trust the flag of the browser |
| `trusted::one_prefix_cannot_reach_top10` | The simulated day of ALGORITHMS-R1 §8 (120,000 reads, 2,000 stories, 300 carrier prefixes) plus one prefix with 432,000 readers on one story; the same over 1,000 chapters | The attacker adds at most 117 in both cases, and the story is not in the first ten. Order of the 50 best: rank correlation at least 0.99 | count per chapter; no weight |
| `hot::vectors` | A: 100 reads now. B: a follow, a comment and a rating 12 h later. C: a new story with its boost (50) and first chapter (30) at the time of A. Order now, and 10 days later without events. A chapter every minute for 3 days | R = 6.644, 4.585, 6.322, so A, C, B, both times. The spam stays under 3.42 · 30. Stories hidden meanwhile are not in the list | decay from the last chapter; boost at every publish |
| `rank::movement_against_baseline` | Baseline of the right day per kind (hot 1, week and all time 7, month 30 days ago): places up, down, same, new, dropped out. 120 stories with equal scores. A reader asks 1,000 times during the replacement | Movement = old place − new place; new ones are marked. 100 entries, equal scores by id, the same at each run. The reader never sees a mixture or an empty list. An unchanged list refreshes no page | compare with the last run; delete, then insert |
| `anomaly::steady_49_per_minute` | 49 reads a minute from one address; 5,000 reads from 300 prefixes; 10⁶ quiet windows (Poisson, μ = 25); a five-fold jump; the first hour after a new chapter | The first is flagged within an hour (ratio under 0.15 from read 1,000 on). The normal story and the new chapter are not. No false alarm in the quiet windows; the jump within 3 windows. One row a day, and **no read is removed** | baseline that includes the present window |

## ST-02 — Readers online, statistics, control room (4 tests)

| Test | Setup and steps | Must hold | Plant |
|---|---|---|---|
| `presence::matches_naive_set` | 100,000 signs of 5,000 readers with a fixed clock; then silence; then 150,000 different readers; a reader with two tabs | Equal to a simple set at every minute. Gone 5 to 6 minutes after the last sign. At most 100,000 entries. Two tabs count once. Always 204 | count signs; remove by request time |
| `studio_stats::no_missing_days` | 30 days with reads on 4 of them; the period before is empty; chapters with 1 of 1 and 40 of 100 rereads; a foreign story | 30 points, 26 of them 0. The change is `null`, not infinite. The second chapter is hotter. Today is marked as incomplete. Foreign: 404 | leave out empty days; plain ratio |
| `kpis::shared_computation` | 10 viewers for 60 s, one ask a second; one source fails; no samples from 12:00 to 13:00; `ha`, `binh` | At most 13 computations. The failed number is `null` with a mark, the others are right. The gap is exactly 4 × `null` among the 96 points, never 0. Without the capability 403 | one failure breaks all; fill gaps with 0 |
| `activity::merge_equals_sort` | 4 sources with 500 random entries, many with equal times; pages of 7. One transaction commits 1 s late. With and without `audit.view` | Equal to one sorted list, no loss, no repeat. The late entry appears. Audit rows only with the right. No e-mail address, no chapter text | one common cursor by time |

## NT-01 — Notifications (4 tests)

| Test | Setup and steps | Must hold | Plant |
|---|---|---|---|
| `fanout::equals_set_union` | Random lists S and A (0 to 5,000, overlap 0 to 100%), page sizes 1, 2, 7, 1,000. The author follows the own story. Ten chapters. The chapter is hidden after the third step | Everybody in S ∪ A exactly once, without the author. One row "10 chương mới". After hiding no further step | next cursor = larger of the two last ids |
| `fanout::crash_between_steps` | The worker is killed before and after the commit of each step | Nobody left out, nobody twice, and the run ends | enqueue the next step after the commit |
| `inbox::all_up_to_seen` | 150 notices; "all read" with the newest seen id while a new one arrives; ids of another reader; a hidden story; the 91st day | The new one stays unread. The number shows 99 at most. Foreign ids change nothing, and the answer does not tell. The hidden story has a line without a link. Two queries | `update … where user_id` without the limit |
| `decisions::texts` | Each action × target × reason code; the internal note holds `zzghichú`, the staff member is `ha`; the event twice | The right Vietnamese text for each pair, one notice. Neither the note nor `ha` nor the reporter is in the payload or the answer | whole decision in the payload |

## MO-01 — Moderation (7 tests)

| Test | Setup and steps | Must hold | Plant |
|---|---|---|---|
| `reports::distinct_people` | `binh` reports 5 times, `mai` once, `lan`, a guest; a hidden target; the 11th report of a day. Copyright form: 1, 10, 11 addresses, a foreign one, one with our name in the path (`https://evil.example/thuvienvocuc…`) | 2 reporters; the reason of `binh` is the last one. `lan` and the guest are refused. Same answer whether or not a case existed. Contact data only in its own table, in no log; gone 2 years after the end of the case | count rows; check with `contains` |
| `queue::parallel_claim` | 20 staff members claim one case at once, 50 rounds. Release; expiry at 5:00 and 5:01 minutes; claim again by the same person. 200 cases with random due times | One wins; the others see who has it. After 5 minutes it is free. A new claim gives a new token. The list is sorted by due time and id, complete over pages. `vy` gets `auth.mfa_required` | read, then update |
| `decide::action_matrix` | Target (story, chapter, comment, user) × action (approve, reject, hide, restore, dismiss) × person. The case about own content; one's own report; the target changed since loading | Equal to the table in the test. Own content and own reports: refused. Changed: 412. No reason: 422 | check the capability of the queue only |
| `decide::all_or_nothing` | A fault put in after each step: lease check, facade, close, audit, event. The same decision twice at once | After a fault: case open, content unchanged, no audit row, no event. Otherwise exactly one audit row and one event | event before the commit |
| `lease::late_decision_refused` | A claims, the lease runs out, B claims, A decides, then B | A gets the conflict and changes nothing; B succeeds. A token from another case is refused | check the person instead of the token |
| `sanctions::duration_by_capability` | `ha` and `khoa`: 30 days, 30 days + 1 s, for ever; `phuc`: 31 days, for ever; targets `an`, oneself, `ha` by `khoa`, `phuc` by `ha`; reason of 9 and 10 characters; a new one over an active one; lift | 30 days for staff, more only for admins. The four targets are refused. The new one replaces the old one; both stay in the history. Lifting ends only the active one | compare days rounded down |
| `auto::repeat_one_case` | `story_submitted` twice and in parallel; the story withdrawn before the handler runs; the event lost, then the hourly check | One case. None for the withdrawn one. The check opens the missing one with one `WARN` | open from the event without reading the state |
