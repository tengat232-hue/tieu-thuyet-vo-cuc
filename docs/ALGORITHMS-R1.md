# Algorithms of Release 1

Status: proposed (2026-12-24). Companion to [ALGORITHMS.md](ALGORITHMS.md) and [ALGORITHMS-MATH.md](ALGORITHMS-MATH.md): those two stay valid. This file adds only what they leave open and names what it changes. A module spec cites the section it needs; read only that section.

Numbers marked *simulated* come from the scripts in [release-1/sim/](release-1/sim/), with synthetic data and a fixed seed. They show that a rule behaves as intended; they are not measurements of our site.

| § | Topic | Used by |
|---|---|---|
| 1 | Rate limits with a bounded table | PL-02 |
| 2 | Job lanes, and merging jobs without losing an update | PL-01, UI-03, UI-09 |
| 3 | Cache removal that cannot be undone by a late loader | PL-02, ID-01 |
| 4 | One effect per event, one answer per request | PL-02 |
| 5 | Login throttling that cannot lock out the owner of an account | ID-01 |
| 6 | One-time codes | ID-03 |
| 7 | Counting state changes | CM-01, CM-02 |
| 8 | Trusted reads for rankings | ST-01 |
| 9 | Unusual traffic | ST-01 |
| 10 | Rankings and movement | CM-02, ST-01 |
| 11 | Search with typing errors | CT-05 |
| 12 | Drafts and autosave | CT-03, UI-09 |
| 13 | Paragraph ids after an edit | CT-03 |
| 14 | Refreshing pages twice | CT-04 |
| 15 | Followers: two sorted lists, one notification | NT-01 |
| 16 | Order of the review queue | CN-03 |
| 17 | Reading state of one reader | CN-02, LB-01 |
| 18 | Readers online | ST-02 |
| 19 | Covers | MD-01 |
| 20 | Layouts computed on the server | UI-02, UI-03 |
| 21 | Alerts without false alarms | OP-02 |

## 1. Rate limits with a bounded table

GCRA (ALGORITHMS-MATH §10) keeps one number per key, the theoretical arrival time TAT. An attacker who invents keys must not fill the memory, and removing a key must not give away free requests.

**Lemma.** A key with TAT ≤ now behaves exactly like a key that is not in the table: the next request sets TAT = now + T in both cases. So such a key can be removed at any time. ∎

**Rule when the table is full of live keys:** look at 8 random keys and remove the one with the smallest TAT. The removed key gains at most (TAT − now)/T ≤ b requests, once. Never refuse a new key because the table is full: that would let one attacker block everybody.

**Two limits on one request** (address and account): check both first, then charge both under one lock order (address, then account). A refused request charges nothing. Otherwise an attacker could use up an account's limit with requests that are refused anyway.

**Answer:** `429` with `Retry-After` = ⌈TAT − τ − now⌉ seconds.

**Tests:** `ratelimit::gcra_equals_token_bucket` (vectors `gcra`), `ratelimit::expired_key_equals_missing_key`, `ratelimit::refused_request_charges_nothing`, `ratelimit::memory_bounded` (1,000,000 invented keys, table ≤ 100,000).

## 2. Job lanes, and merging jobs without losing an update

**Lanes.** Four slots (a worker with fewer than 3 slots reserves none); lanes `urgent`, `normal`, `heavy`. One slot takes only urgent jobs, and at most one slot runs a heavy job. Free slots take the oldest due job of the highest lane they may run.
- An urgent job therefore never waits for a normal or heavy one. With 100 publishes an hour and 2 s per refresh, the reserved slot is busy ρ = 0.056 of the time, and the mean wait is ρ/(1 − ρ)·E[S]·(1 + c²)/2 ≈ 0.12 s for c = 1, plus the polling interval.
- Normal jobs keep at least 2 slots, so they cannot starve.

**Merging.** Many jobs only say "bring X up to date". One waiting job for X is enough, but a request that arrives while the job **runs** may come after the job has read its data. The row gets a flag `run_again`:

| Row for the key | Request arrives | Job ends |
|---|---|---|
| none | insert, waiting | — |
| waiting | touch the row (see below) | — |
| running | `run_again = true` | flag set: back to waiting, flag cleared, `attempt_base = attempts`; otherwise finished |

`attempts` itself is never set back: it is the fencing token, and a worker that lost its lease could otherwise finish a later run of the same row. The attempt number is `attempts − attempt_base`.

**Theorem.** After the last request for X commits, a run of X starts that reads the data of that request.
*Proof.* Every request locks the row (`on conflict … do update`, never `do nothing`). *Waiting:* the claim uses `skip locked`, so it cannot take the row before the request commits; the run starts after the commit and sees the data. *Running:* the job's end also needs the row lock, so it comes after the commit, sees the flag and schedules a new run. *None:* the insert becomes visible with the commit. ∎

**`run_at` of a merged request means "no later than", never "not before".** Requests for one key share one row and keep the earliest time, and a request during a run starts the next run at once. So "now" and "again in 15 s" under one key become one run, now, and the second is lost. Whatever must not run early (a second refresh, the start or end of a banner) is an ordinary job with its own key.

With `do nothing`, a worker can claim and read between the request's statement and its commit; the update is lost. *Simulated:* all interleavings of 4 requests: without the flag 3 end states miss an update, with it none.

The browser has the same problem with autosave and with follow buttons. It uses the same four states: `clean`, `dirty`, `saving`, `saving+dirty`. At most one request is in flight, and the last wish always wins.

**Tests:** `lanes::urgent_starts_with_100k_waiting`, `lanes::heavy_at_most_one`, `coalesce::random_interleavings_lose_nothing`, `coalesce::uncommitted_request_is_not_missed`, `coalesce::rerun_keeps_fencing`.

## 3. Cache removal that cannot be undone by a late loader

A session is cached for 30 s. Logout deletes the row and removes the cache entry. A loader that read the row **before** the deletion can put the entry back **after** the removal: the session lives on for up to 30 s.

**Rule.** Each key has a version counter in a small table. `invalidate(key)` increases it. A loader remembers the version before it reads the database and stores its result only if the version is unchanged. The counter is kept for longer than the longest loader (30 s) and then forgotten.

**Theorem.** After `commit; invalidate(key)` returns, no later `get(key)` answers with data from before the commit.
*Proof.* A loader that read old data took its version before the increase, so its store is refused. A loader that starts later reads after the commit. ∎

Order matters: first commit, then invalidate. For "all sessions of a user" the key is the user, checked together with the session's own key.

**Tests:** `cache::late_loader_cannot_resurrect` (a loader held at a barrier), `cache::single_flight`, `cache::ttl_jitter_within_10_percent`, `cache::memory_bounded`.

## 4. One effect per event, one answer per request

**Events.** `platform::once::once(conn, handler, event_id) -> bool` inserts into `platform.handled_events` in the handler's transaction; `false` means "already done". ALGORITHMS-MATH Theorem 4 then holds **as long as the row outlives every possible repeat**. Jobs are deleted 7 days after they end, so rows are kept for 30 days.

**Requests.** `Idempotency-Key`: the row (user, key, hash of the body) is inserted first in the use case's transaction, and the answer is written into it before the commit.
- A second identical request waits at the unique index until the first commits, then returns the stored answer.
- The same key with another body: `422 request.idempotency_mismatch`.
- If the first transaction rolls back, its row disappears and the second request runs normally.
- Only a success is stored; an error rolls back and frees the key. Rows live for 24 h.

**Tests:** `once::repeat_has_no_effect`, `idempotency::concurrent_twins_one_effect`, `idempotency::other_body_422`, `idempotency::rollback_frees_the_key`.

## 5. Login throttling that cannot lock out the owner of an account

Blocking an account after some failures lets anybody lock out a reader by typing wrong passwords. Blocking only addresses does nothing against many addresses. Three limits work together:

| Limit | Key | Rule |
|---|---|---|
| A | account + IP prefix | 5 free failures, then a delay of min(15 min, 30 s·2^(k−5)) after failure k |
| B | account, all addresses | after 3 failures a captcha is needed (skipped while the flag `captcha` is off, its value at the start; the flag is about the login only); above 20 failures an hour only **known devices** may try |
| C | IP prefix | class `auth` of PL-02 |

**Known device:** after a successful login the browser gets the cookie `__Host-vc_dev2` = device id, user id, `password_version`, HMAC, valid for 1 year or until the password changes. It grants nothing; it only exempts the device from limit B. The owner's phone therefore always gets in, whatever an attacker does from elsewhere.

**Numbers.** Limit A: at most 5 + 5 + (1,440 − 15.5)/15 ≈ 105 guesses a day from one prefix. Limit B: at most 480 a day for one account from everywhere. The 100,000 most common passwords are refused at registration, so these guesses hit a chosen password only by luck. Passwords reused from leaked lists are the job of the captcha and of 2FA.

**Memory.** Argon2id takes 19 MiB; at most 4 run at once (76 MiB). At most 20 logins wait; the next one gets `503` with `Retry-After: 2`. Unknown e-mail addresses are checked against a fixed dummy hash, so the answer takes as long as for a real account.

**Tests:** `throttle::delays_match_table`, `throttle::known_device_survives_attack`, `throttle::attacker_guess_budget` (a simulated day), `login::unknown_email_same_work`.

## 6. One-time codes (TOTP, RFC 6238)

Accept the time steps t − 1, t and t + 1. **Store the last accepted step and accept only a larger one**, in one statement (`update … where last_step < $step`): a code that somebody has watched cannot be used a second time, also not in parallel.

A random guess succeeds with p = 3·10⁻⁶. With limit A of §5 (about 101 tries a day) that is 0.03% a day, for an attacker who already has the password. **From many networks this limit does not hold** (#300): 1,000 networks would have 27% a day. So there is a second counter per account:

`update users set mfa_failures = mfa_failures + 1 where id = $1 and mfa_failures < 10 returning mfa_failures`

**The try is counted before the code is compared**; no row means that the step is closed. An accepted code sets the counter to 0. Login, `reauth`, `disable` and recovery codes share it. At most 10 guesses then have a chance of 3·10⁻⁵ in all, from however many networks and however much in parallel. The step is opened by a new password through the mail. Only somebody with the right password or a stolen session can close it, so it is no cheap way to lock out a reader; the owner gets an e-mail when it closes.

Recovery codes: 10 codes of 80 random bits, stored as SHA-256, each used once with the same kind of statement.

**Tests:** `totp::rfc6238_vectors`, `totp::replay_refused_in_parallel`, `totp::window_is_three_steps`.

## 7. Counting state changes

A counter such as "visible comments of a paragraph" is changed at many places: create, hide, restore, delete. Hand-written `+1` and `−1` drift apart. Instead there is one function v(state) ∈ {0, 1}, and every change adds **v(after) − v(before)**, computed in the statement that changes the state.

**Theorem.** If every change of an object's state adds v(after) − v(before) in the same transaction, the counter equals Σ v(current state) at every commit. *Proof:* the sum telescopes for each object. ∎

- Ratings use the vector (1, r, r²): a change from 3 to 5 stars adds (0, 2, 16). This feeds `rating_count`, `rating_sum`, `rating_sq_sum`.
- Two parallel changes of one object are ordered by its row lock (`select … for update`).
- **Hot-ranking votes are different:** only the **first** follow, rating or comment of a reader for a story counts (ALGORITHMS-MATH §3). `community.first_votes (user_id, story_id, kind)` decides, with `on conflict do nothing`.
- A nightly job compares 1% of the counters with a real count and writes a `WARN` for each difference. It repairs nothing silently.

**Tests:** `counts::random_walk_equals_recount`, `ratings::delta_vector`, `votes::toggle_counts_once`.

## 8. Trusted reads for rankings (#124)

A guest can throw away cookies, so one address can produce about 432,000 "readers" a day at the nginx limit. Displayed counts stay as they are; **rankings** use a weighted number.

**Counting rule** (owner, #122): 80% scrolled **and** at least max(20 s, words / 1,500 min) on the page. The 20 s also handle a short chapter on a large screen (#293). The read marker keeps the milder rule, so the browser may send two beacons: one for the marker, one when the strict rule is met.

**Weight.** Let c be the reads of guests from one IP prefix (/24 or /48) for one **story** on one day. They add

f(c) = c for c ≤ L, and f(c) = L·(1 + ln(c/L)) for c > L, with **L = 10**

- f is continuous, increasing, and has slope 1 at L, so there is no edge to play with.
- A flush that raises c by δ adds f(c + δ) − f(c). The sum telescopes to f(c): **the result does not depend on how reads are spread over flushes.**
- Per story, not per chapter: otherwise a story with 1,000 chapters could be read 1,000 × L times.
- Logged-in readers with a confirmed e-mail count fully, at most 60 reads an hour.

*Simulated* (120,000 reads a day, Zipf over 2,000 stories, 60% of the readers behind 300 mobile-carrier prefixes):

| L | most that one prefix can add | place 10 needs | prefixes needed for the top 10 | order of the real top 50 (rank correlation) |
|---|---|---|---|---|
| 5 | 62 | 1,139 | 19 | 0.999 |
| **10** | **117** | 1,231 | **11** | **0.999** |
| 20 | 220 | 1,305 | 6 | 1.000 |
| 50 | 503 | 1,385 | 3 | 1.000 |

**Limits, stated openly.** The protection grows with the size of the site: at 2,000 reads a day one prefix is still enough for the top 10. During the first months the ranking pages therefore also need §9 and a person who looks at them. A network of many hijacked devices is not stopped by any rule of this kind.

**Privacy.** The table keeps HMAC(key of the day, prefix), 8 bytes. The key is random, lives only in the database row of the day and is deleted with the partition after 2 days.

**Tests:** `trusted::split_invariant`, `trusted::one_prefix_cannot_reach_top10`, `trusted::carrier_order_kept`, `counted::rule_boundaries`.

## 9. Unusual traffic

The 60-second Poisson test (ALGORITHMS-MATH §12) stays. It misses a slow, steady attack, so a daily look is added.

- **Diversity test:** real readers come from many networks. For each story and day, ratio = trusted guest reads / raw guest reads. Flag when raw ≥ 1,000 and ratio < 0.15.
  - 49 reads a minute from one address: flagged within the first hour.
  - 70,560 reads a day spread over 200 prefixes: ratio 0.13, flagged.
  - 5,000 reads from 300 prefixes, a normal busy story: ratio 0.91, not flagged.
  - 1,000 reads from 3 prefixes, for example one school: 0.14, flagged. That is a known false alarm.
- **Jump test:** flag when the last 24 h exceed 5 × the best day of the last 7 days + 1,000, and no chapter was published in the last 48 h.
- One entry per story and day in the control room, for a person to judge. **Nothing is removed or hidden automatically.** (ALGORITHMS-MATH §12 names the staff queue; `moderation` may not depend on `stats`, while `console` may, so the entry appears there.)

**Tests:** `anomaly::poisson_false_alarm_rate`, `anomaly::steady_49_per_minute`, `anomaly::new_chapter_burst_is_normal`.

## 10. Rankings and movement

- **Hot:** ALGORITHMS-MATH §3, fed with trusted reads (§8) and first votes (§7).
- **Weekly, monthly:** Σ trusted reads over the last 7 or 30 Vietnam days, today included. **All time:** Σ trusted reads. **New:** first published in the last 30 days, newest first.
- Top 100 of each kind with a bounded heap, O(n log 100). Equal scores are ordered by story id, so the result is the same every time.
- A new list replaces the old one in one transaction; readers never see half a list.

**Movement: a change.** DATA-MODEL §6 compares with the previous snapshot. Hot is computed every 10 minutes, so the arrows would nearly always show 0. Instead, one list per kind and Vietnam day is kept as a baseline, and movement = baseline rank − rank:

| Kind | compared with |
|---|---|
| hot | yesterday |
| weekly, all time | 7 days ago |
| monthly | 30 days ago |

A story that is not in the baseline shows "Mới". With 100 places, 5 kinds and 31 days this is at most 15,500 rows.

**Tests:** the `hot::*` tests of ALGORITHMS-MATH §3, `rank::ties_stable`, `rank::movement_against_baseline`, `rank::replace_is_atomic`.

## 11. Search with typing errors (#125)

**Observation.** Normalised Vietnamese has only about 2,200 different syllables (*generated* from initials and rhymes). A misspelt word is therefore looked up in the **list of words that exist in our titles, pen names and tags**, instead of comparing trigrams of whole titles.

**Search:**
1. `normalize_vi(q)`, at most 8 words; the last word is also a prefix.
2. Exact search: `to_tsquery('simple', w₁ & w₂ & … & wₘ:*)` on the GIN index.
3. Fewer than 5 results: for each word of 3 or more letters, take all known words **one edit** away (insert, delete, replace, swap). Allow **one** changed word per query. Words of up to 2 letters must be exact.
4. Show exact results first, then the others, with "Có phải bạn muốn tìm …".

*Simulated* (20,000 titles from 2,179 words): with one typing error, the right title is in the first five in 99.2% of 1,496 queries, and first in 96.9%. The two bad examples of #125 ("toan chuc cao thu" / "Toàn Năng Pháp Sư", "vo cuc" / "vo dich") are not returned. The price: about 41% of random word combinations find some title with one word changed. That is why these results come last and carry the question.

**Cost of common words.** "vo" can match thousands of stories, and `ts_rank_cd` reads every document. So search has its own narrow table `catalog.story_search (story_id, doc, title_norm, popularity, last_chapter_at)`, and:
1. candidates = the 500 most popular matches **plus** all stories whose title starts with the query (B-tree on `title_norm`);
2. only these are scored with ALGORITHMS §7.
An exact title is therefore never lost. An unpopular story that matches only through its synopsis can be lost for very common words; that is accepted.

**Suggestions** come from memory (ALGORITHMS §7): one entry per word start, sorted. 50,000 titles with about 4.5 words give 225,000 entries, roughly 5 MB. "ton" finds "Kiếm Tôn". Entries where the accents match the typed accents come first.

**Tests:** `search::one_typo_found`, `search::unrelated_not_found`, `search::exact_title_first_even_if_unpopular`, `suggest::word_start`, `search::p95_50k_stories` (rare and common words apart; the target of 10 ms is still unproven).

## 12. Drafts and autosave

DATA-MODEL stores a revision at every save. With autosave that is one 6 KB row every few seconds: 2 hours of writing would leave about 700 rows and 4 MB behind. **Change:** autosave writes one row, `catalog.chapter_drafts (chapter_id, title, content, version, base_revision_id)`. A revision is created only by "Đăng" or "Cập nhật chương".

- **When to save:** 2 s after the last key, and at the latest 15 s after the first unsaved change. At most 15 s of work are at risk on the server; a copy in the browser covers those too.
- **Two tabs:** `update … set version = version + 1 where chapter_id = $1 and version = $2`. No row changed means `412`; the writer sees both versions and chooses. Nothing is overwritten silently.
- One request at a time, with the four states of §2.

**Tests:** `draft::two_tabs_one_wins`, `draft::no_revision_on_autosave`, `autosave.at_most_15s_unsaved`, `autosave.last_text_wins`.

## 13. Paragraph ids after an edit

The editor keeps ids. Pasted or imported text has none, and comments must not lose their paragraph.

1. **Unchanged paragraphs:** longest common subsequence on paragraph hashes (Myers, O((N + M)·D)). They keep their ids.
2. **Changed paragraphs:** inside each gap between unchanged ones, choose the assignment in reading order with the largest total trigram similarity, using only pairs of at least 0.6. Dynamic programming, O(a·b) for a gap of a old and b new paragraphs. If a·b > 250,000, the gap gets new ids.
3. Everything else gets a new id.

**Theorem.** The result is injective and keeps the order: no id is used twice, and no two paragraphs swap their comments. *Proof:* both steps choose strictly increasing pairs, and step 2 works only between neighbours of step 1. ∎

*Simulated* (40 texts of 80 paragraphs, half of them edited, some deleted or inserted):

| words changed in an edited paragraph | id kept | id lost | wrong id |
|---|---|---|---|
| 5% | 99.9% | 0.1% | 0 |
| 15% | 97.6% | 2.4% | 0 |
| 30% | 84.1% | 15.9% | 0 |

A lost id is harmless: the comments move to the chapter's own list ("Đoạn văn này đã được tác giả chỉnh sửa"). A wrong id would put a comment under another text, and that did not happen.

**Tests:** `anchor::injective_and_ordered`, `anchor::unchanged_keep_ids`, `anchor::edited_words_kept`, `anchor::worst_case_time`.

## 14. Refreshing pages twice (#234, #252)

A refresh joins a page build that is already running, and that build may have read the data before the change. nginx has the same gap for a request that is on its way.

**Rule.** After a change, the pages are refreshed at once and **a second time 15 to 16 s later**.

1. The change asks for a merged job per scope (§2), for example `story:<id>`. By the theorem of §2 a run starts after the commit.
2. **The first thing this run does** is to plan the second refresh, in a transaction of its own: an ordinary job with `run_at` = k seconds and the key `again:<scope>:<k>`, where k = ⌈now + 15 s⌉. Then it refreshes the pages.
3. The second job refreshes the same scope and plans nothing.

It must not be a merged job: a change 10 s after another one would share its second refresh, only 5 s after the change, while an old build may still be running. With the second in the key, changes within one second share a job, and at most 17 of them wait per scope, however many changes there are. If the run is repeated after an error, it plans another one, which is harmless.

**Theorem.** Let R be the longest time a build can take. If the second refresh starts at least R after the commit, it stores a page with the change. *Proof:* a build that is still running then started after the commit. Step 2 runs after the commit, so its time is late enough for every change that the run has seen; a later change causes a run of its own. ∎
R = 10 s (API timeout, BACKEND §3) plus rendering, so 15 s. A build that takes longer is cut off by the web server's own limit, which must be below 15 s.

The second refresh is a must for hiding and takedowns. For a normal publish it is cheap: 4 pages. The new chapter is then built twice, both times by the worker and never by a reader; this is what L4 counts in Release 1 (IC-5).

**Tests:** `refresh::slow_build_is_replaced` (a build held open during the change, and a second change 10 s after the first), `refresh::hidden_page_gone_within_20s`.

## 15. Followers: two sorted lists, one notification

A new chapter goes to the followers of the story and of the author, once per person. Both lists are read in pages of 1,000, sorted by user id.

**Merging two pages S and A correctly.** The next page of one list may contain ids smaller than the last id of the other. So only ids up to the **boundary** are used: the smaller of the last ids of the pages that are full (no boundary if neither is full). The next cursor is the boundary.

**Theorem.** Each person who follows during the whole run gets exactly one notification. *Proof:* the cursor strictly increases, and every id between two cursors is in one of the two pages, because both were read from the old cursor and neither ends before the boundary. ∎

- Each job handles one step and enqueues the next one **in the same transaction**. A crash repeats one step, and the unique key absorbs it.
- **One row per story, not per chapter:** an unread notification for the same story is updated to (min first, max last chapter). Minimum and maximum can be repeated in any order without changing the result. Ten new chapters give "10 chương mới", not ten rows.

**Tests:** `fanout::equals_set_union` (random lists and page sizes), `fanout::crash_between_steps`, `fanout::ten_chapters_one_row`.

## 16. Order of the review queue

"Priority first" lets copyright cases push a harmless case back forever. Every case gets a **deadline** instead, and the queue is ordered by it (earliest deadline first).

due = created + SLA(kind) / (1 + log₂(r)), where r is the number of different reporters. It only ever moves forward in time (minimum of old and new).

| Kind | SLA |
|---|---|
| `minors`, `violence` | 2 h |
| a story that waits for its review, `harassment`, `hate`, `sexual` | 12 h |
| `copyright`, `spam`, `other` | 24 h |

With several reasons the shortest SLA counts, and r counts everybody. r is at least 1.

- For one reviewer, this order minimises the largest delay (Jackson's rule), and no case waits forever: only cases created before its deadline can come first.
- It is one indexed column. Nothing has to be recomputed as time passes.
- *Simulated* at 94% load: no case late; with strict priorities 0.24% late, by up to 2.1 h.

**Claiming a case** is a lease of 5 minutes with a random token. A decision needs the current token, so a reviewer whose lease has run out cannot overwrite a colleague's decision.

**Tests:** `queue::due_only_moves_earlier`, `queue::no_starvation`, `lease::late_decision_refused`.

## 17. Reading state of one reader

- **Progress** is the last-writer-wins register of ALGORITHMS-MATH §7 with the time server_now − max(0, client_now − client_updated_at).
- **Read chapters** are a bitmap, bit n − 1 for chapter n: 125 bytes for 1,000 chapters, at most 20,000 chapters. Merging is a bitwise OR, so a repeat changes nothing. `mark_read` returns the old bit, which tells a first reading from a re-reading.
- **Guest data after login:** at most 200 stories, merged with the same two operations. Sending it twice is harmless.
- **"Sắp đọc xong":** order by published chapters − current chapter, for values above 0. A library holds at most 2,000 stories, so the server sorts it in memory (about 22,000 comparisons), and no other module's table is read.

**Tests:** `progress::merge_is_semilattice` (arrival times, retries, wrong clocks), `bitmap::or_is_idempotent`, `bitmap::boundaries`, `merge::twice_equals_once`.

## 18. Readers online

Six buckets of one minute, each with the number of readers last seen in that minute, and a map reader → minute. A sign of life moves a reader from an old bucket to the current one: O(1). "Online" is the sum of the last five **complete** minutes and the current one, so a reader disappears 5 to 6 minutes after the last sign. 1,000 readers send 17 signs a second. The map holds at most 100,000 readers.

**Tests:** `presence::matches_naive_set`, `presence::expires`, `presence::memory_bounded`.

## 19. Covers

- **Reading:** type from the first bytes, size from the header **before** decoding; at most 24 megapixels (72 MB decoded, the worker has 384 MB), one picture at a time.
- **Crop to 2:3** with the largest possible area. Too wide: width = ⌊2h/3⌋, centred. Too high: height = ⌊3w/2⌋, 30% of the excess cut at the top and 70% at the bottom, because titles and faces are mostly in the upper part.
- **Sizes:** 160, 320, 640 wide in WebP, never enlarged, plus 1200 × 630 for shared links.
- **Dominant colour:** a histogram of 16³ colours, the fullest cell among those that are neither nearly white nor nearly black, and the mean of its pixels. The mean of the whole picture would be brown for most covers. Text on it is white or ink, whichever has the higher WCAG contrast.

**Tests:** `cover::crop_area_is_maximal`, `cover::never_enlarged`, `cover::no_metadata`, `cover::header_limit_before_decode`, `cover::dominant_not_average`.

## 20. Layouts computed on the server

Both layouts are plain formulas: the same on server and phone, no layout jump, no script needed to see them.

**Genre stars.** Star i (0 = most stories) sits at angle i·137.508° and radius s·√(i + ½). This is the pattern of a sunflower.
*Computed:* for 8 to 40 stars the smallest distance is 1.546·s. Touch targets need 44 px, so s = 28.5 px; 29 genres then need a circle of 304 px, or 348 px with the targets: **it fits a phone of 360 px.** The area of a star grows with the number of stories.

**Milestones on the story thread.** Milestones x₁ ≤ … ≤ xₙ need labels at least g apart, as close to their places as possible: minimise Σ(yᵢ − xᵢ)² with yᵢ₊₁ − yᵢ ≥ g. With zᵢ = yᵢ − i·g this becomes "find the nearest increasing sequence", solved exactly by *pool adjacent violators* in O(n). Labels then move only where they would overlap. In 300 random cases with 4 labels, 3,000 random changes each found nothing better. The thread is made longer when n·g is larger than its length.

**Tests:** `stars.min_distance`, `stars.fits_360px`, `thread.labels_never_overlap`, `thread.matches_brute_force`.

## 21. Alerts without false alarms

- **Error rate:** more than 2% errors in 5 minutes **and** at least 10 errors. Without the second condition, one error among 50 requests at night would wake the owner.
- **Repeats:** one message per kind in 30 minutes, with the number of suppressed ones; one message when it is over.
- **Disk:** Holt's forecast (ALGORITHMS-MATH §13), warning below 30 days, and always above 80%.
- **Silence is an alarm too:** a check outside this machine expects a sign every 5 minutes; backups and nightly jobs report success, and a missing report is an alert.

**Tests:** `alert::one_error_at_night_is_quiet`, `alert::throttled_with_count`, `forecast::linear_growth_exact`, `alert::missing_backup_report`.
