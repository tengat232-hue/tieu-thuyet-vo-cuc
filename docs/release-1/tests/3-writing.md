# Test design 3: stories, writing, search

Read [README.md](README.md) §1 and §2 first.

## CT-01 — Public catalog (3 tests)

| Test | Setup and steps | Must hold | Plant |
|---|---|---|---|
| `genres::distinct_count` | A parent with 3 children; stories in one child, in two children, in the parent and a child; one hidden, one draft, one approved without a chapter. Tags "Tu Luyện", "tu luyen", "TU  LUYỆN". Seed twice. Block "Tu Luyện" in the setting, then take it off | Each visible story counts once per genre and parent. The three others never count. One tag with the first spelling. The tree is the same after the second seed. A tag without a visible story is not public. A blocked tag is in no public answer, and is back afterwards | sum of the children; count hidden ones |
| `list::pages_equal_full_sort` | 5,000 random stories with many equal values. Every sort × 20 random filters × page sizes 1, 20, 50. A cursor used with other filters; a broken cursor; `limit` 51. 50,000 stories for the time | The pages put together equal one sort in the test. Both cursors: 422. The worst case under 20 ms, no sequential scan. Page 100 costs at most 1.5 times page 1 | sort without the id; `offset`; plain mean for the rating sort |
| `story_page::state_table` | Every state × with and without a published chapter × `GET` story, chapters, thread, chapter 1. Two renames. 3,000 chapters | Visible only when approved with a chapter. Hidden or taken down: 410 `story.gone`. Draft, waiting, rejected, deleted and unknown: 404, **same body**, so nothing reveals a draft. Both old addresses name the current one in one step. 3 pages, no chapter missing | 403 for a draft; redirect to the next slug in the chain |

## CT-02 — Studio stories (6 tests)

| Test | Setup and steps | Must hold | Plant |
|---|---|---|---|
| `author::pen_name_lookalike` | `chi` is "Mộc Lan". `dung` tries "Moc Lan", "MỘC LAN", the decomposed form, "Mộc  Lan", "Mộc\u200bLan", "Mộc Lam". 20 at once try the same new name. The role cannot be granted (fault put in) | Only "Mộc Lam" passes. One of the 20 wins. Without the role there is no profile. A second call returns the existing profile | unique on the raw name; two transactions |
| `studio_story::foreign_is_404` | Each Studio route as guest, reader without a profile, `dung` on a story of `chi`, `chi`, `ha` | 401, 403, **404**, success, 404. Foreign and unknown are equal byte by byte. Nothing changed. The test takes the list of routes from `openapi.json`, so a new route is covered | query without `author_id`; 403 for a foreign one |
| `studio_story::parallel_same_title` (Q4) | 100 stories "Kiếm Tôn" at the same time. One is renamed, then a new "Kiếm Tôn". `If-Match` with an old version. 2 and 3 genres, 10 and 11 tags. Tags of 1, 2, 30 and 31 characters, `#Trọng Sinh`, `a_b`, an emoji, a blocked tag in another spelling | 100 different slugs `kiem-ton`, `-2` … `-100`. The old slug is not given to the new story. Old version: 412, nothing changed. The search row changes in the same transaction. Tags: 2 and 30 are saved, `#` is removed; the others give 422 on `tags` and nothing changes | choose a free slug before the insert; free the slug after the rename |
| `review::transition_table` | 6 states × 8 actions: submit, approve, reject, hide, restore, take down, edit, delete. Approve and reject at the same time, 50 rounds | Equal to the table below. One of two decisions wins; the other gets the conflict, and there is one event. Approving a story with 3 waiting chapters gives the visibility event and hot events once | no row lock; allow `submit` for `approved` |
| `review::policy_matrix` | Policy `none`, `untrusted`, `all` × `chi` (trusted), `dung` (new), `dung` after the first approval; with 0 and 1 published chapters; synopsis of 49 and 50 characters | `none`: approved at once. `untrusted`: `chi` at once, `dung` waits, later at once. `all`: everybody waits. Without a published chapter, or with 49 characters: refused in every case | trust from the number of stories instead of approvals |
| `milestones::validation_table` | 0, 50, 51 entries; titles of 0, 1, 60, 61 characters; a chapter twice, a draft, one of another story, one that does not exist, wrong order. The same list again | Each error names its position. A refused list leaves the old one. Order follows the chapter number. The equal list causes no event and no refresh | save the good rows; position counted from 1 in one place and 0 in another |

Table for `review::transition_table` (D1, D2; `—` = `story.invalid_transition`, nothing changes):

| State | submit | approve | reject | hide | restore | take down | edit | delete |
|---|---|---|---|---|---|---|---|---|
| draft | waiting or approved, by policy | — | — | hidden | — | hidden, legal | draft | deleted |
| waiting | — | approved | rejected | hidden | — | hidden, legal | waiting | deleted |
| approved | — | — | — | hidden | — | hidden, legal | approved | deleted |
| rejected | — | — | — | hidden | — | hidden, legal | **draft** | deleted |
| hidden | — | — | — | — (same state) | state before; after a takedown only an admin | hidden, legal | hidden | deleted, slug blocked |
| deleted | — | — | — | — | — | — | — | — |

## CT-03 — Writing (7 tests)

An author's text is the most valuable thing on the site. This pack is critical.

| Test | Setup and steps | Must hold | Plant |
|---|---|---|---|
| `order::matches_naive_list` | 200 drafts, 1,000 random moves, among them 100 into the same gap. Try to move a published chapter. Delete number 5 of 9 and publish another | Always the order of a plain list. Published ones cannot be moved. The new chapter is 10; 5 stays empty; "next" of 4 is 6 | no renumbering when the gap is used up; give the number again |
| `draft::two_tabs_one_wins` | Two tabs load version 7. Both save at the same time, 50 rounds. The loser sends its text again with the new version | One 200, one 412 with the current version **and its text**. No round loses both. Without `If-Match`: 428. A document that is not valid changes nothing | version checked in a separate query; 412 without the text |
| `draft::no_revision_on_autosave` | 1,000 saves of 6 KB. Then a draft for a published chapter. 300 KB, and 300 KB + 1 byte | One draft row, no revision, readers still see the old text. Median under 10 ms. The larger one is refused | a revision per save; readers see the draft |
| `publish::parallel_numbers` (Q2) | 50 drafts of one story published at the same time by 50 connections | Numbers 1 to 50, no gap, no repeat. Counters, events and revisions: 50 each. No deadlock | `max + 1` without the lock |
| `publish::double_click` | The same publish twice at once and once more later. A fault after each step of the transaction, one at a time. An update of a published chapter. A chapter of a story that waits for its review | One chapter, one event, equal answers. After each fault the draft is unchanged and nothing is published. The update sends no notification. The waiting story: chapter published, but no event, no refresh, no hot vote | remove the draft before the revision is written; event outside the transaction |
| `anchor::injective_and_ordered` | 2,000 random edits: change words, delete, insert, move, join, split, paste a paragraph twice, two equal paragraphs. 2 × 5,000 different paragraphs | No id twice. Kept ids are in the old order. No id belongs to a text with a similarity under 0.6. Under 1 s | accept crossing pairs; ids by hash only |
| `anchor::unchanged_keep_ids` | 80 paragraphs; delete, insert or change others at each position in turn. 15% of the words of a paragraph change | Every unchanged paragraph keeps its id. At least 95% of the changed ones too. A chapter whose paragraphs are all equal still gives a valid result | compare by position |

## CT-04 — Hiding and refreshing (4 tests)

| Test | Setup and steps | Must hold | Plant |
|---|---|---|---|
| `visibility::roundtrip_all_states` | Story and chapter in every state: hide, restore. Hide twice. Take down a story whose cover a second story uses too; author deletes and creates again with the same title; `ha` and `an` restore | The state before comes back exactly. The second hide changes nothing. After a takedown the slug stays blocked and the cover is gone from both stories, with a notice to the second author; `hide` leaves the cover. `ha` is refused, `an` succeeds and the cover is back | restore always to `approved` |
| `visibility::absent_everywhere` | A hidden story, a hidden chapter, a story taken down, each with the word `zzkhuất` in title, tag, synopsis and text. Call **every** public route of `openapi.json` and every public facade | `zzkhuất` appears nowhere, no id either; counts do not include them | forget the thread; forget the counts of a genre |
| `refresh::affected_table` | Each kind of change: publish, title, cover, genre, tag, slug, visibility, milestone; first, middle and last chapter; 450 paths | Exactly the scopes, tags and paths of the two tables in the spec, written out in the test. A removed genre is refreshed as well as the new one. A new title is on every chapter page. A rename refreshes the old and new address. 450 paths run in 3 jobs, none lost | forget the chapter before; cut at 200; refresh only the new genre |
| `refresh::slow_build_is_replaced` | A page build is held open; the chapter is hidden; the job runs; then the old build ends and stores its page. Then a second change 10 s after a first one, with a build that is held open from just before the second one for 9 s. 100 changes in one minute | Within 20 s the page is gone. Both changes get a refresh at least 15 s after their own commit. Per scope at most 1 merged job and 17 second ones wait, and the last change is on the page | only one refresh; the second one at once; the second one as a merged job |

## CT-05 — Search (4 tests)

| Test | Setup and steps | Must hold | Plant |
|---|---|---|---|
| `search::one_typo_found` | 20,000 generated titles, 300 labelled queries: exact, without accents, one letter missing, added, changed, swapped, in each word. An exact title with popularity 0 among 5,000 popular matches. Input `&\|!:*'`, `"`, a NUL, 100 and 101 characters, 9 words | With one error at least 95% in the first five. Without an error: first place, always. `didYouMean` only with corrected results. Strange input: never a 5xx. The 9th word and the 101st character: 422 | candidates only by popularity; raw text into `to_tsquery` |
| `search::unrelated_not_found` | "toan chuc cao thu" with "Toàn Năng Pháp Sư"; "vo cuc" with "Vô Địch"; "ta" with "Tà"; a word with 2 errors; two words with one error each | None of them is found, except "ta" → "Tà", which is exact without accents | two changed words; edit distance for words of 2 letters |
| `search_api::one_cache_key` | "kiem ton", "Kiếm Tôn", " KIEM  TON ", decomposed. 10,000 random queries. 5 slow searches at once. A title with `<b>` | One load for the four. The cache stays within its limit. The fifth waits at most 300 ms, then 503. Marks fit the accented text, given in characters, not bytes | key from the raw text; positions in bytes |
| `suggest::word_start` | 50,000 titles. "ton", "tôn", "kiem to", one letter, a letter in the middle of a word. A story is hidden, then the clock moves by 10 min | "ton" finds "Kiếm Tôn Vô Cực". "tôn" puts "Tôn" before "Tồn". Two letters are the minimum. The middle of a word finds nothing. The hidden story is gone. p99 under 1 ms, under 20 MB. During a rebuild every query gets an answer | search only from the start of the title; build in place |

## MD-02 — Import and export (6 tests, may move to a later release)

| Test | Setup and steps | Must hold | Plant |
|---|---|---|---|
| `encoding::legacy_vietnamese_detected` | One chapter in UTF-8 with and without mark, UTF-16, Windows-1258, TCVN3, VNI; an English text; a text of 5 words | The same text from all six. The short one says `sure = false`. Nothing is silently wrong | decide by the first match |
| `book::zip_ratio_and_paths` | A bomb (ratio 1,000), 2,001 entries, 101 MB in many files, `../x`, `/etc/x`, a nested zip, a cut file | Each refused within 1 s, under 100 MB of memory, no file outside memory. The limit works **while** unpacking: a false size in the header does not help | trust the size in the header |
| `book::no_external_entities` | DOCX and EPUB with an entity that reads a local file, one that calls a URL, and nested entities | Nothing is read, no connection opens, the memory stays flat | default settings of a parser that expands |
| `import::formats_table` | The same book of 3 chapters as TXT, MD, DOCX, EPUB. A fault at chapter 2 of the confirmation. Confirm twice. 501 chapters | The same titles and text, with bold and italic where the format has them. After the fault: no chapter. Twice: once. 501: refused | commit per chapter |
| `export::roundtrip` | Export as TXT, MD, EPUB, then import. 2,000 chapters. A fourth export in one hour. A story of another author | Equal blocks except ids; in TXT without bold and italic. Under 50 MB. The fourth: 429. Foreign: 404. The EPUB passes `epubcheck` | collect everything in memory |
| `import.unsure_encoding` | Page test: the server says `sure = false`; choose another encoding; go back and forth; two skipped pictures | It cannot be confirmed before a choice. The ticks survive. "2 hình đã bị bỏ qua" is shown | confirm button always active |
