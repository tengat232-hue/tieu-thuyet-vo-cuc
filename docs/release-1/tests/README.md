# Release 1: test design

Status: proposed (2026-12-25). The owner approves it by merging the pull request.

The specs name 186 acceptance tests. This folder says for each one what it sets up, what it does, which result is right, and which mistakes it must catch. Test authors turn it into packs; coders do not need to read it.

| File | Modules | Tests |
|---|---|---|
| [1-ground.md](1-ground.md) | PL-01 to PL-03, CN-01 to CN-03 | 37 |
| [2-accounts.md](2-accounts.md) | ID-01 to ID-03, MD-01 | 29 |
| [3-writing.md](3-writing.md) | CT-01 to CT-05, MD-02 | 30 |
| [4-readers.md](4-readers.md) | LB-01, CM-01, CM-02, ST-01, ST-02, NT-01, MO-01 | 36 |
| [5-pages.md](5-pages.md) | FE-01, FE-02, UI-01 to UI-10 | 41 |
| [6-whole-site.md](6-whole-site.md) | OP-01 to OP-04, IC-5, and the visual check | 13 |

PL-01 and FE-01 have their packs on `main` already. They are listed only for completeness. Texts for handing a module to another AI: [HAND-OVER.md](../HAND-OVER.md).

## 1. How to read a row

| Column | Meaning |
|---|---|
| Test | the exact name from the spec's "Required tests" |
| Setup and steps | what the test does, with the values to use |
| Must hold | the assertions. A test without all of them is not finished |
| Plant | faults to build into the reference on the `verify/` branch, one at a time. **Each one must turn this test red.** A fault that stays green means that the test is too weak |

A criterion that no row covers belongs to the coder's own tests. The mutation check judges those.

## 2. Common ground of all packs

**People.** Every pack that needs accounts uses these, so results can be compared. The fixture is written once, with the ID-01 pack; before that a pack puts the actor into the request extensions (PL-02).

| Name | Role | State |
|---|---|---|
| `an` | admin, `is_owner` | active, 2FA |
| `phuc` | admin | active, 2FA |
| `ha` | staff + `staff-moderation` | active, 2FA |
| `khoa` | staff + `staff-support` | active, 2FA |
| `vy` | staff + `staff-moderation` | active, **no** 2FA |
| `chi` | author | active, trusted |
| `dung` | author | active, no approved story |
| `binh`, `mai` | reader | active, e-mail confirmed |
| `lan` | reader | `unverified` |
| `son` | reader | suspended until the fixed clock + 2 h |
| `tu` | reader | banned |
| guest | — | — |

**Clock.** Time is an argument, never read inside the code under test. The clock starts at `2027-01-15T10:00:00Z`, which is 17:00 in Vietnam. Tests that cross a day use `16:59:59Z` and `17:00:00Z`.

**Text.** Every test with text uses at least one title with accents in composed and in decomposed form (`Kiếm Tôn Vô Cực`), one emoji and one `<script>`.

**Rules**
1. PostgreSQL 18, never a mock. The application role is `vocuc_app`, not the owner of the tables.
2. Races use a barrier or a held transaction. A test never sleeps to "make a race likely".
3. A race test is run 50 times inside the test; one wrong round is a failure.
4. Random tests print their seed and compare with a second, simple solution written in the test.
5. "Refused" always means three assertions: status, error code, and **nothing changed in the database**.
6. A limit is tested at the limit and one past it.
7. Numbers of queries are counted, not estimated.
8. Times in CI are medians of 5 runs. A time limit in a test is at least 5 times the median of the reference, except where the spec sets the number.
9. A negative test first proves that the positive case works. Otherwise it also passes when the feature is missing.

## 3. Order

Packs are written in the order of the waves in [RELEASE-1.md](../../RELEASE-1.md) §2, one wave ahead of the coders. Inside a wave:

| Wave | Order | Why |
|---|---|---|
| 0 | OP-01 | PL-01 and FE-01 are done |
| 1 | CN-01, PL-02, PL-03, OP-04 | CN-02 waits for CN-01 |
| 2 | CN-02, ID-01, MD-01, OP-02 | CN-03 waits for CN-02 |
| 3 | CN-03, CT-01, CT-04, ID-03, ID-02 | CN-03 opens most of the later work |
| 4 | FE-02, CM-02, CM-01, LB-01, CT-05, NT-01, ST-02 | FE-02 opens nine page modules |
| 5 | CT-02, CT-03, then the pages, ST-01, OP-03 | UI-04 waits for FE-02 |
| 6–7 | UI-05, MO-01, MD-02, IC-5 | UI-05 waits for UI-04 |

## 4. When Release 1 is ready

All of these, each with a link to its proof:

1. 186 of 186 tests are green on `main` (180 without MD-02, if it moves to a later release).
2. Mutation score: 100% for critical parts, 85% for the rest.
3. Every planted fault of this folder was caught.
4. `scripts/check-release.py` finds no `server.not_built`.
5. The four checkpoints of IC-5 pass on a copy of the production setup.
6. The visual check in [6-whole-site.md](6-whole-site.md) is signed by the owner, screen by screen.
7. Every row of SECURITY.md §1 (T1 to T11) has a proof ([6-whole-site.md](6-whole-site.md) §4).
8. A backup of the release was restored on another machine.

## 5. Contradictions found while designing the tests

### Decided by the owner on 2026-12-25 (what the site does)

| # | Question | Decision |
|---|---|---|
| Q1 | May a reader with an unconfirmed e-mail log in? | **Yes**, with `verified: false`: read, use the shelf, follow, ask for a new mail. No comments, ratings or reports |
| Q2 | Shortest chapter | No lower limit except one non-empty block. Below 300 words the page warns before publishing |
| Q3 | Comments of accounts younger than 24 h | At most 5 an hour |
| Q4 | Story title and synopsis | Title 2–120 characters. Synopsis at most 3,000, and at least 50 **when submitting**; a draft may have less. Chapter titles stay 1–150 |

**Q5:** the hourly backups of OP-01 also go to the second machine, as the owner chose for the daily ones (M0-36), not to R2. The spec is written for it.

### Decided here (how it is built)

D1 to D5 are also written into the specs of the modules, because coders do not read this folder.

| # | Point | Decision |
|---|---|---|
| D1 | CT-02 allows `hide` only for approved stories, CT-04 for every state | `hide` works in every state except `deleted`, and `restore` returns to the state before |
| D2 | `submit` on a rejected story | refused with `story.invalid_transition`; any saved change turns `rejected` into `draft`, which can be submitted |
| D3 | Error codes that no spec names | `auth.bad_credentials` 401, `auth.suspended` 403, `auth.banned` 403 (both only after the right password), `auth.captcha_required` 403, `auth.busy` 503, `comment.closed` 403, `comment.duplicate` 409 |
| D4 | Lines of a chart for whole numbers | the smallest step of 1, 2, 5 × 10ᵏ that needs at most 6 lines, the line at 0 included, never below 1; the axis reaches at least 4 |
| D5 | `f(c)` in the database | `double precision`; tests compare with a relative error of 10⁻⁹ |
| D6 | A day in a test | the Vietnam day, through the one function in `kernel` |
