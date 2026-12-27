# Test design 6: the whole site

Read [README.md](README.md) §1 and §2 first.

## 1. Operation

| Test | Setup and steps | Must hold | Plant |
|---|---|---|---|
| `network.web_cannot_reach_db` (OP-01) | The real compose file, without root. From each container try every port of every other one, by name and by address. The way back to the old file | `web` does not reach the database, neither by name nor by address; `api` and `worker` do. The database reaches no address outside its network. The page refresh by `worker` still works. After the way back the site runs | both networks on `web` |
| `restore.full_cycle` (OP-01, Q5) | Write chapters all the time; at a known moment destroy the machine; restore on an empty one from the second machine only, following the written steps. A damaged archive; a wrong key; the server's key tries to delete | Loss under 20 minutes. Ready in under 2 hours. Row counts and the checksums of 1,000 chapters are equal. The damaged file is noticed before it replaces anything. No reading without the key, no deleting with the server's key. The pages show the restored text | archive without the last segment |
| `alert::one_error_at_night_is_quiet` (OP-02) | 1 error of 50; 9 of 100; 10 of 500 (2%); 11 of 500; a job waiting 1:59 and 2:01 min; a backup of 25:59 and 26:01 h; a certificate with 14 and 13 days; an alarm for 95 minutes; a restart in the middle; Telegram silent | Only 11 of 500 and the second of each pair. Messages at 0, 30, 60, 90 minutes with the number of suppressed ones, and one at the end. The restart repeats nothing. Requests are answered as before | share without the minimum of 10; state only in memory |
| `heartbeat.follows_health` (OP-02) | Fake outside service; stop the database; stop the worker; start again | No signal while one of them is down; the next within 5 minutes. The address is in no log | signal from a timer that checks nothing |
| `cache.same_bytes_all_routes` (OP-03) | Every public page through the real nginx: guest, `binh`, `an`; then hide a chapter | Equal bytes. The hidden page is gone within 20 s for all three. The page cache is refreshed before the CDN, also after an error. 95 addresses: 4 requests | another cache for members |
| `cache.personal_never_stored` (OP-03) | Personal routes with a deliberately wrong header `public, max-age=600`; a public page with `Set-Cookie`; a new route that no list names; a forged `CF-Connecting-IP` | Never stored; the second reader never gets the first one's answer. The new route is not stored. The forged address is ignored | "do not cache" as a list instead of the default |
| `edge.random_addresses_memory` (OP-03) | 100,000 made-up addresses of 5 forms; at the same time the recorded session of a normal reader, played 20 times | `web` grows by less than 20 MB, and the disk cache stays in its limit. The reader is never limited | store every 404 |
| `settings.only_where_needed` (OP-04) | The real compose file, with a different known value for every setting; the same with an `.env` from before the module, and with all new names empty. `check` and `check --release` in `migrate` with the real image: everything set; nothing set; half of each pair; a key of 63 digits. The two commands are cut out of `deploy/README.md` and run in an empty home folder: once, a second time, and with an `.env` whose last line has no line end | Each value is in exactly the containers of the table in the spec, compared as a whole and not only for the names that are searched. The old `.env` works. Half a pair and the short key: refused, the setting is named, no value is shown. The new `.env` has exactly seven secrets with a value, all different, 64 hexadecimal digits, mode 600; the captcha lines are empty. The second command adds each key once, prints none, and changes nothing the second time | the two keys on `web`; `:?` instead of `:-`; one name forgotten in `migrate`; the old pattern `*SECRET=`; the pattern `*_KEY=`; a new key each time |
| `media.survives_update` (OP-04) | On an engine without root, with the image built from the real Dockerfile: old compose file, new one, a file written into the volume as the user of `api`; an update, the way back, the new file again. A second time with a volume that an image without the folder created first | The volume is called `vocuc_media`. Writing works in both cases, and the worker reads the same bytes. After every step the file is there, unchanged. `web` and `migrate` do not have the volume. Nothing outside the volume can be written except `/tmp` | no folder in the image; the folder owned by root; the volume only on `api`; `tmpfs` instead of the volume; the volume named `vocuc_media` in the file |

## 2. IC-5: the four checkpoints

Real server, worker, PostgreSQL, nginx, Mailpit and browser. Each runs at 360 px and 1440 px, and leaves its report in `reports/IC-5.md`.

**`ic5.accounts`**
1. A guest reads two chapters: no personal request.
2. Registers, does **not** open the mail, tries to comment: is told why not.
3. Confirms, logs in on phone and laptop. The place in the chapter of the guest is there on both.
4. Forgets the password, sets a new one: both devices are logged out.
5. An old cookie, saved in step 3, opens nothing.
6. `ha` sets up 2FA and gets into the queue; the same code a second time does not work.
7. The reader leaves; the name is gone from the comments, also in the cached pages.

**`ic5.write_review_read_comment`**
1. `dung` becomes an author, uploads a cover, writes in two tabs, publishes the first chapter, submits the story.
2. As a guest the story is 404, not in the search, not on the home page.
3. `ha` approves with the keyboard. **Within 5 s** the story is on its page, on the home page and in its genre; in the suggestions within 10 minutes.
4. `binh` follows, reads and comments on paragraph 3.
5. `dung` publishes chapter 2: `binh` gets one notice. `dung` changes paragraphs 1 and 5 of chapter 1: the comment is still at paragraph 3, and there is no notice.
6. `mai` reports the comment. `ha` hides it: one audit row, one notice.
7. A copyright request arrives, `an` takes the story down: **within 20 s** it is gone everywhere, for guests and members; `dung` learns the reason.

**`ic5.numbers_and_rankings`**
1. A generated day with known sums: 30 stories, 20,000 reads, follows, ratings and comments, across midnight in Vietnam. One attacker with changing cookies.
2. Story page, Studio, control room and ranking show the generated numbers, and agree with each other.
3. The attacker's story is not in the first ten, and is listed as unusual. Its displayed reads are not cut.
4. The worker is killed three times during the day. The sums do not change.

**`load.1000_readers`**
- 1,000 readers, one page every 40 s (25 pages a second), 10% logged in, search and comments among them; one minute of five times as much after a new chapter. From outside, three runs, the median counts.
- p95 of the chapter page under 800 ms, errors under 0.1%, no container over its memory limit, and the other sites on the machine answer as before.
- Needs a time window from the owner. Stops by itself when the error rate is over 5% for 30 s.

## 3. Visual check

The 186 tests say whether the site works, not whether it is beautiful. The first release showed that this gap matters, so each screen also passes these two steps.

**By machine, for each screen below** (new job `visual`, not a pack): pictures at 390 px and 1440 px with the same data every time; the reader also in the themes Vàng and Đêm (the other pages have only one theme).
- The picture stands beside its prototype in the report of the pull request.
- After the owner's approval it becomes the reference. A later change of more than 0.1% of the pixels needs a new approval.
- Fonts: no sign of the Vietnamese alphabet comes from a replacement font. Contrast at least 4.5. No text is cut.
- Each screen has four states: full, empty, loading, error.

**By the owner:** looks at the pictures, then writes "approved" or what is wrong. **A page module is not finished without this approval.**

| Screen | Compared with | Module |
|---|---|---|
| Home | `prototypes/homepage-p-vong-vo-cuc.html` | UI-01 |
| Genres | `prototypes/genre.html` | UI-02 |
| Story page | `prototypes/story-detail.html` | UI-03 |
| Reader | `prototypes/reader.html` | UI-04, UI-05 |
| Bookshelf | `prototypes/bookshelf.html` | UI-06 |
| Studio | `prototypes/author-studio.html` | UI-08, UI-09 |
| Admin, control room | `prototypes/admin.html` | UI-10 |
| Rankings, search, author page, notifications, account, legal pages, moderation queue | **no prototype yet** | UI-01 to UI-03, UI-06, UI-07, UI-10 |

For the last row a prototype comes first and is approved, before the module starts. Otherwise the coder has to invent the look. The briefs: [06-NEW-SCREENS.md](../../frontend/06-NEW-SCREENS.md).

## 4. Security: proof for each threat

| SECURITY.md §1 | Tests that prove it |
|---|---|
| T1 bulk copying | `ratelimit::memory_bounded`, `list::pages_equal_full_sort` (limit 50), `edge.random_addresses_memory` |
| T2 spam | `comments::place_must_match`, `captcha::fails_closed`, `reports::distinct_people` |
| T3 stolen accounts | the packs ID-01 and ID-02, `totp::replay_refused_in_parallel`, `ic5.accounts` |
| T4 misuse of rights | `roles::seed_equals_domain_table`, `studio_story::foreign_is_404`, `decide::action_matrix`, `roles::guards`, `audit::append_only` |
| T5 injected code | `comments.double_send`, `suggest.newest_wins`, `story.personal_request_only_for_members`, `search::one_typo_found` |
| T6 foreign requests | `csrf::table` |
| T7 bad files | the pack MD-01, `book::zip_ratio_and_paths`, `book::no_external_entities` |
| T8 overload | `login::unknown_email_same_work`, `edge.random_addresses_memory`, `load.1000_readers` |
| T9 lost data | `restore.full_cycle`, `publish::double_click`, `draft.crash_recovery` |
| T10 leaked secrets | `config::pairs_checked`, `settings.only_where_needed`, `network.web_cannot_reach_db`, `bootstrap::only_once` |
| T11 personal data | `deletion::nothing_left_in_schema`, `me::shape`, `cache.personal_never_stored` |

Not proven by any test, and therefore said openly: other programs on the same server that run with administrator rights (risk accepted by the owner until accounts open), and an attack from many hijacked devices.
