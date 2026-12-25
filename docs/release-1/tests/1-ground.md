# Test design 1: ground and contracts

Read [README.md](README.md) §1 and §2 first.

## PL-01 — Ground (8 tests, pack on `main`)

`parts::two_parts_of_one_crate`, `migrations::late_lower_number_runs`, `config::pairs_checked`, `lanes::urgent_starts_with_100k_waiting`, `lanes::heavy_at_most_one`, `coalesce::random_interleavings_lose_nothing`, `coalesce::uncommitted_request_is_not_missed`, `coalesce::rerun_keeps_fencing`: see `acceptance/packs/PL-01/`.

## PL-02 — Request protection (8 tests)

| Test | Setup and steps | Must hold | Plant |
|---|---|---|---|
| `ratelimit::gcra_equals_token_bucket` | All `gcra` vectors. Then 1,000 random arrival rows (rate 0.1–100/s, burst 1–50) against a token bucket written in the test. Then two keys on one request, one of them full | Same decision for every arrival. `Retry-After` is the smallest whole number of seconds after which the next request passes. A refused request leaves **both** keys unchanged | charge the first key before the second is checked; round `Retry-After` down; `<` for `<=` at the edge |
| `ratelimit::memory_bounded` | 1,000,000 invented addresses, one request each, all inside one period. Before, during and after: a normal reader with 1 request a second | Never more than 100,000 entries. The normal reader is never refused. IPv6 addresses of one /64 share one entry, those of two /64 do not | refuse new keys when full; remove the largest TAT; key by /128 |
| `cache::late_loader_cannot_resurrect` | Loader A reads "old" and stops at a barrier. The row changes, commit, `invalidate`. A goes on. Then `get`. Also: 100 callers at once for a missing key; a loader that fails once | After `invalidate` has returned, no caller ever gets "old". 100 callers cause 1 load. The failure is not cached, and the next call loads again | store without comparing the version; `invalidate` before the commit; cache the error |
| `once::repeat_has_no_effect` | A handler adds 1. The same event 10 times one after the other, then 20 times in parallel, then once in a transaction that rolls back, followed by a normal run. Two handlers with the same event | Counter 1 after each group; the rolled-back try does not block the next; each handler has its own effect | key without the handler name; insert in a separate transaction |
| `idempotency::concurrent_twins_one_effect` | Two equal requests; the first is held before its commit. Then: other body, same key; first one rolls back; answer 500; key of another user; key of 64 and of 65 characters; no key | One effect, and both answers are equal byte by byte. Other body: 422 `request.idempotency_mismatch`. After a rollback the second runs. A 500 is not stored. Another user's key is independent. 65 characters: 422. No key: runs each time | look up, then insert; hash without the body; store a 500 |
| `access::matrix` | One test route per extractor: `Session`, `Verified`, `Cap`, `FreshMfa`, `IfMatch`. Each person of the README calls each route. `mfa_at`: 9:59, 10:00 and 10:01 minutes ago, 1 s in the future, missing | The table in the test: guest 401 `auth.required`; `lan` 403 `auth.verify_email` on `Verified`; missing right 403 `auth.forbidden`; staff right without 2FA 403 `auth.mfa_required`; 10:00 passes, 10:01 and the future do not. `IfMatch` missing 428, old version 412. Answers to sessions carry `private, no-store` | check the role name instead of the capability; accept a future `mfa_at`; `Session` for a suspended actor |
| `access::no_middleware_means_guest` | The same routes in a router **without** the session layer, with a cookie, an `Authorization` header and an `X-User-Id` header | Every protected route answers 401. Nothing panics | default actor when the extension is missing |
| `csrf::table` | POST, PUT, PATCH, DELETE × token right / wrong / missing / only in the cookie / only in the header × origin right / foreign / missing / `null` / right host with another port or `http` | Only right + right passes. Everything else 403 `auth.csrf`. GET and HEAD are not checked. `/reads` and `/presence` are exempt, and nothing else is | accept a missing origin; compare with `starts_with`; exempt by prefix |

## PL-03 — Adapters (4 tests)

| Test | Setup and steps | Must hold | Plant |
|---|---|---|---|
| `mailer::vietnamese_roundtrip` | Mailpit as a real SMTP server. Subject `Xác nhận tài khoản – Vô Cực ✨`, a text with 300-character lines and a line that is only a dot. Then `\r\n` in the address and in the subject. Then a server that answers 451, 550, and one that says nothing | Subject and text arrive equal, as plain text. Line breaks: refused before a connection opens. 451 and silence are repeatable, 550 is final; silence ends within 11 s. No log line holds the full address | send HTML; treat 550 as repeatable; log the address |
| `captcha::fails_closed` | A fake Turnstile: success, failure, a token used twice, HTTP 500, broken JSON, `success: "true"` as text, an answer after 6 s, connection refused | Only the first gives `true`. All others `false`, never an error for the reader, within 5.5 s. The secret is in no log | `unwrap_or(true)`; missing time limit |
| `store::key_validation` | `orig/` + 64 hex, `v/<64 hex>/m.webp`; then upper-case hex, 63 and 65 characters, `..`, `%2e%2e`, `/`, `\`, a NUL, an empty name, `.webp.exe`, a full-width slash | The first two are accepted. For every other one no `ObjectKey` can be built, and no file outside the root is opened | check only for `..`; allow upper case |
| `store::atomic_write_under_kill` | A child process writes 20 MB and is killed with SIGKILL at 20 random moments. Two processes write the same key at once. A small full disk | Under the real name there is either nothing or the whole content. Both writers succeed. Full disk: `media.storage_full`, and no temporary file is left after the next start | write directly under the real name; rename without `fsync` |

## CN-01 — Contracts 1 (4 tests)

| Test | Setup and steps | Must hold | Plant |
|---|---|---|---|
| `openapi::all_routes_declared` | Read `openapi.json`. Compare with the list of routes in the spec, written out in the test. Call each route once as `an` | Each route exists with its method, body and answer type. Not built yet means 501 `server.not_built`, never 404 or 200. No route exists that the list does not have | leave out one route; answer with an empty list instead of 501 |
| `roles::seed_equals_domain_table` | Read the capabilities of every role from the database. The expected table is written out from DOMAIN §4 | Equal in both directions: nothing missing, nothing extra. `an` has all of them. A user with two bundles has the union, from one query. A second `is_owner` is refused by the database | one more capability for `staff-support`; owner rule only in code |
| `audit::append_only` | As `vocuc_app`: insert, then `update`, `delete`, `truncate`. A change and its audit row in one transaction that rolls back | Insert works; the other three are refused by the database. After the rollback neither is there. `before` and `after` hold no e-mail address | `grant all`; audit through a second connection |
| `attach::only_own` | Picture of `chi`, states `processing`, `ready`, `failed`. `chi`, `dung` and an unknown id try to attach it. Attach and detach twice | Only `chi`, and not with `failed`. Foreign and unknown give the same answer `media.not_found`, byte for byte. The second call changes nothing | 403 for a foreign picture; no check of the state |

## CN-02 — Contracts 2 (4 tests)

| Test | Setup and steps | Must hold | Plant |
|---|---|---|---|
| `openapi::all_routes_declared` | As in CN-01, for catalog and library | As in CN-01 | As in CN-01 |
| `blocks::vectors_from_plain_text` | The extended vectors: verse with single line breaks, blank lines, a byte order mark, `\r\n`, a tab, U+0000, U+202E. Then parse, store, read, render | Verse keeps its lines. The mark at the start is gone. Control characters are refused with the path of the block. Every document of the old vectors is still valid | turn `\n` into a space; strip instead of refuse |
| `migration::on_seeded_database` | A database at the state of v0.1.0 with the seed plus 200 stories and 20,000 chapters. During the migration one connection reads a chapter every 50 ms and one writes read counts | Under 10 s. No reader waits longer than 500 ms. Row counts and the text of 100 random chapters are unchanged. Running it again does nothing. The old program still answers the chapter page afterwards | `alter table … set not null` on the large table without a prepared check; a column without a default |
| `story_cards::order_and_query_count` | 100 ids in random order, among them 3 unknown, 2 hidden and 1 twice | Answer in the order asked; unknown and hidden ones are left out; at most 2 queries for 1, 10 and 100 ids | sort by id; one query per story |

## CN-03 — Contracts 3 (5 tests)

| Test | Setup and steps | Must hold | Plant |
|---|---|---|---|
| `openapi::all_routes_declared` | As in CN-01, for the remaining crates | As in CN-01 | As in CN-01 |
| `followers::sorted_and_complete` | 2,500 followers with random ids; pages of 1, 7, 1,000. Between two pages one follower with a smaller id leaves and one with a larger id arrives | Strictly increasing across pages. Everybody who followed all the time appears exactly once | `>=` in the cursor; order by time |
| `upsert::order_and_repeats` | Notices for chapters 5, 3, 9, 3 in all 24 orders, each also repeated; 1,000 readers in one call. One reader has already read the notice | One row with first 3, last 9, whatever the order. A read notice stays as it is, and a new row appears | `last = excluded.last` without the larger one; unique key without `read_at is null` |
| `ensure_case::parallel_one_case` | 50 parallel calls for one target, 1 to 50 reporters. Then the case is closed and a new report arrives. Kind `spam`, created at the start of the clock | One case. Due after 24 h / (1 + log₂ r): r = 1: 24 h, 2: 12 h, 4: 8 h, 8: 6 h. A later call with fewer reporters does not move it back. After closing: a second case | look up, then insert; overwrite `due_at` |
| `partitions::ahead_and_dropped` | As `vocuc_app`, clock moved day by day over 10 days, once with a gap of 5 days | Partitions for today and 3 days ahead always exist; those older than 2 days are gone, with the day key. A read at 16:59:59Z and one at 17:00:00Z are in different days. No read is refused after the gap | days in UTC; keep the key |
