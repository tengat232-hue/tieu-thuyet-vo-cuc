# Test design 5: pages

Read [README.md](README.md) §1 and §2 first. Page tests run against the fake API of FE-01, in Chromium and WebKit, at 360 px and 1440 px. How the pages **look** is checked in [6-whole-site.md](6-whole-site.md) §3.

**Every page test also asserts**, through one shared helper: no horizontal scrolling, no console error, axe without a serious finding, no request that the fake API does not know, and with `prefers-reduced-motion` no running animation.

## FE-01 — Frontend ground (5 tests, pack on `main`)

`testapi.typed_answers`, `features.no_import_from_another_feature`, `ui.axe_all_states`, `ui.dialog_focus`, `ui.controls_by_keyboard_and_touch`: see `acceptance/packs/FE-01/`.

## FE-02 — Page frame and common parts (4 tests)

| Test | Setup and steps | Must hold | Plant |
|---|---|---|---|
| `shell.same_html_for_members` | Load every public page as guest, as `binh`, as `an` | The HTML is equal byte for byte. A guest makes no personal request. Without JavaScript every link works | name in the server HTML |
| `wish.random_clicks_converge` | 300 random rows of clicks, delays (0–5 s) and errors, answers out of order; fixed clock. The same for `useAutosave`. `loginHref` with `//evil`, `/\evil`, `https:evil`, `/a?b=c` | Never two requests at once. At rest the display equals the last answer of the server. After an error the old state and a message. Text is never unsaved for more than 15 s, and hiding the page saves at once. The first three lead to `/` | set the state from an old answer; new timer at each key without the 15 s |
| `cover.reserves_space` | Slow, missing and broken pictures; 24 cards at 360 px | Layout shift 0. A broken picture gives the paper cover, always the same one for an id. The phone never loads 640 px. Numbers: 999, 1,2K, 12,4K, 1,2M | height only after loading; random pattern |
| `chart.nice_ticks` | Highest value 0, 1, 4, 5, 6, 7, 10, 11, 25, 26, 1,000, 1,234,567; a series with a gap; the table with the keyboard | Step 1, 1, 1, 1, 2, 2, 2, 5, 5, 10, 200, 500,000 (D4). The line has a gap. The hidden table has the same numbers, "không có dữ liệu" in the gap. Sorting is in the address | round to the next power of ten; connect over the gap |

## UI-01 to UI-03 — Home, genres, story

| Test | Setup and steps | Must hold | Plant |
|---|---|---|---|
| `orbit.even_speed` | The table of 128 steps at 1,000 equal times; the crossing; off-screen; hidden tab | Distance between equal times within ±2%. At \|x\| < 0.18a the covers are faded. No animation frame while it is not visible | equal steps of the angle |
| `ranking.movement_texts` | Up 3, down 2, same, new; each of the five kinds; kind `abc`; 100 rows | "tăng 3 hạng", "giảm 2 hạng", "giữ hạng", "Mới", as text for screen readers, not only a colour. The page names the time and what it is compared with. `abc`: 404. No client script | sign reversed |
| `stars.min_distance` | 1 to 40 genres, 100 random sizes | Distance at least 44 px between centres. 29 genres fit 360 px (348.3 px). The lines never cross. Each star is a link with a name | i instead of i + ½ |
| `suggest.newest_wins` | Type "kiem ton"; answers arrive in reverse order; Telex input with composition events; arrow keys, Enter, Escape; a title with `<b>` | The newest query wins. No request during composition. `<b>` is text. Without JavaScript the form leads to `/tim-kiem` | show each answer as it arrives |
| `story.personal_request_only_for_members` | Guest and member; 3,000 chapters; jump to 1,500; title `</script><script>alert(1)`; 4 and 5 ratings; old address | Guest: 0 personal requests, member: 1. Under 80 KB of script. One step to the chapter. The search-engine data is valid JSON, and nothing runs. The rating appears there from 5 on. 308 to the new address | ask, then ignore the 401 |
| `thread.labels_never_overlap` | 0 to 50 milestones at random places, all at one place, 1 chapter; 300 cases with 4 labels against a brute-force search | Never an overlap. The sum of squares is the smallest one found. The error of the arc length is under 0.5% of the length. Each milestone is a link with a name | push labels only downwards |
| `actions.random_taps_converge` | 20 quick taps on shelf, follow, stars with slow, wrong and lost answers; a guest taps, logs in and comes back after 9 and 11 minutes | At rest the display equals the server. The wish of the guest is carried out once after 9 minutes and not after 11. The stars work with arrow keys | send every tap |
| `author.cached_html` | Author page as guest and member; an author without stories; a deleted author; follow | Equal HTML, no personal data. A clear page without stories. Deleted: 404 | member's follow state in the HTML |

## UI-04 to UI-06 — Reader, comments, shelf

| Test | Setup and steps | Must hold | Plant |
|---|---|---|---|
| `settings.bad_values` | Stored: nothing, broken JSON, 201 characters, size 999, theme `<img>`, prototype keys; storage forbidden; each theme; change the size in the middle of a chapter | The default for each wrong field, the others are kept. The first painted frame has the right theme. The place moves by at most 1 px. Works without storage. The script is under 1 KB, and its hash is in the CSP | apply the value before checking it |
| `swipe.table` | dx 79 and 80; dy = dx/2 and a little more; 599 and 601 ms; start at 23 and 25 px from the edge; two fingers; selected text; arrow keys inside and outside a field; first and last chapter | Exactly the cases of the table turn the page, once. Nothing happens in a field, at the first or last chapter | ignore the edge; `\|dx\| > \|dy\|` |
| `place.binary_equals_linear` | 5,000 paragraphs of random height, 10,000 positions; idle for 61 s; hidden tab; leaving twice; close in the middle and open again | Same paragraph as a simple search. Hidden and idle time does not count. Each signal once. The place is there again | `<=` at the edge; send on both leaving events |
| `comments.double_send` | Send twice on a slow line; an error; not logged in; a page that repeats an entry; `<img onerror>` | One comment, same key both times. The text stays in the field after the error and after the login. Every entry once. Text only | new key at the second try |
| `markers.no_shift` | Counts arrive 3 s after the first paint for 1,000 paragraphs; scroll through; switch off and on | Not one pixel of movement. No task over 50 ms. One request. The sheet is loaded only when opened. Off: no marker | marker inside the line |
| `inbox.answered_leaves` | Answer, hide, undo at 9 s and 11 s, filter "chưa trả lời" | The answered one leaves the filter. Undo restores at 9 s and is no longer offered at 11 s | filter only when loading |
| `spine.widths_fit` | 1, 10, 100, 1,000, 1,584, 20,000 chapters; light and dark covers; a merge that is cut off; remove and undo | 44, 49, 54, 59, 60, 60 px. Five spines and four gaps fit 360 px. Text contrast at least 4.5. The local data is removed only after the answer | no upper limit; delete before the answer |
| `notices.vietnam_days` | Notices at 16:59:59Z and 17:00:00Z, browser in Los Angeles; "all read" while a new one arrives | Two groups, "Hôm nay" and "Hôm qua" by Vietnam time. The new one stays unread. The bell changes at once | time zone of the browser |

## UI-07 — Account and legal pages (4 tests)

| Test | Setup and steps | Must hold | Plant |
|---|---|---|---|
| `auth.errors_at_field` | Each error code of ID-01 and ID-02; 429 with 90 s; paste into the password field; a password manager; `?tiep=//evil`; open the confirmation link only | The message stands at its field, is spoken, and the typed text stays (not the password). A countdown from 90. Only own pages after the login. **Opening the link confirms nothing.** The token is gone from the address and was in no request except the confirmation | general message at the top; confirm when loading |
| `reset.same_text` | Known and unknown address; a used link; a link that is too old | The same words and the same time for both. The others offer a new link | "Không tìm thấy email" |
| `qr.decodes` | 20 random secrets, e-mail addresses with accents and `+`; read by a decoder in the test. Then the recovery codes; delete with a wrong handle | Each code gives the exact address. No request to another host. The codes cannot be skipped. Nothing is deleted without the handle | error level or mask wrong; picture from a foreign service |
| `legal.version_matches` | Registration and the page of the terms; each legal page and the 404 page without JavaScript | The version sent equals the version shown. All pages have their text. The 404 page has status 404 and a search field | version written in two places |

## UI-08 and UI-09 — Studio

| Test | Setup and steps | Must hold | Plant |
|---|---|---|---|
| `merge.three_way_table` | For each field: unchanged, changed by me, by the other, by both equally, by both differently | Only the last case asks. Both changes stay in all others. Cancel loses nothing | the later one overwrites everything |
| `cover.crop_matches_server` | The crop cases of MD-01 and 100 random sizes; cancel; each reason for a failure; an answer after 61 s | The preview shows exactly the part of the server. Cancel stops the upload. Each failure has its own text. Then "vẫn đang xử lý" with a button | round up |
| `order.keyboard_equals_mouse` | 50 random moves with both; slow answers; one error; published chapters; 3,000 rows | Same order. Requests one after the other. After the error the order of the server. No handle on published ones. The new place is spoken | send moves in parallel |
| `milestones.row_errors` | 50 and 51; title of 60 and 61; the same chapter twice; an error of the server with a position; save without a change | The error stands in its row. Without a change no request | one message for the whole form |
| `stats.today_incomplete` | 7 days with a gap; nothing to compare with; heat levels 0 to 4 | Today is dotted and named as incomplete. "—" instead of a percentage. The heat is also a number | today as a normal point |
| `blocks.roundtrip_property` | 1,000 random valid documents; 1,000 random edits: split, join, paste from Word, undo | `fromTiptap(toTiptap(d))` equals d, ids included. Never an id twice. After a split the first part keeps the id. Only allowed marks. A key in 10,000 words costs under 50 ms | new ids at each conversion |
| `draft.crash_recovery` | Kill the browser 20 times at random moments while typing; the copy is newer / older / has another base; 412; storage forbidden | At most 1 s of text is missing. Newer with the same base: offered. Another base: both are shown. The version not chosen is still there on day 7 | overwrite the copy when loading |
| `publish.saves_first` | Type and publish within 100 ms; double click; the save fails; a story that waits for its review | The last letter is published. One request. If the save fails, nothing is published and the text is there. The page says who will see it and how many are notified | publish the version of the last autosave |

## UI-10 — Staff pages (4 tests)

| Test | Setup and steps | Must hold | Plant |
|---|---|---|---|
| `queue.keyboard` | J, K, A, R, H, ? in the list and while typing; the claim is lost; undo at 9 s and 11 s; a reported link; `ha` and `khoa` | Keys act only outside fields. R and H ask for a reason. Lost claim: the buttons stop, and the page says who has the case. Links cannot be clicked. Only buttons for one's own rights | keys also in the field |
| `room.partial_data` | One number missing; three errors in a row; hidden tab; 5 new rows while reading | "—" with the age of the old number, never 0. Next tries after 15, 30, 60, 120 s. Hidden: no request. The list does not move; "5 mục mới" | 0 for a missing number |
| `reauth.repeat_once` | `auth.mfa_required`, then a right code; then the same error again; cancel; own row, row of the owner | The request is repeated once with the same key, not twice. Cancel keeps the form. No buttons in the last two rows. The list of rights that come and go equals the roles | repeat until it works |
| `banner.vietnam_time` | Browser in Los Angeles; start 12:00, end 13:00; end before start; no reason; a value with HTML in the audit | 05:00Z and 06:00Z are sent. The last two are refused at their field. HTML is text | `new Date(value)` |
