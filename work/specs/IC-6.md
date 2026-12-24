# IC-6 — Checkpoint: write, review, read, talk

- Layer: e2e
- Depends on: CT-07, CT-08, CT-11, CT-15, MD-03, MD-04, MO-03, MO-04, MO-06, NT-02, NT-03, CM-02, CM-03, UI-02, UI-11, UI-18, UI-20, UI-21, UI-22, UI-23, UI-25, UI-27, UI-28, UI-06, UI-07, UI-09, UI-14, CT-05, CT-06, CT-09, CT-13, CM-04, CM-06, CM-07, MO-02, MD-02, NT-04, PL-10
- Status: draft (the owner approves it by merging the Release 1 spec set)
- Size check: one folder or file

## Goal
The main loop of the site works from the first word to the notification.

## Context pack (the ONLY things the agent reads besides this spec)
- `docs/INTEGRATION.md` §9
- `docs/ROADMAP.md` §3.3

## Interfaces you can use
**CT-07** — Studio: create, change and delete a story: Handlers of the part `studio_story`.

**CT-08** — Submit a story and its review state: `POST /studio/stories/{id}/submit`; bodies of `approve_story` and `reject_story` (part `review`).

**CT-11** — Publish a chapter, update a published one: `POST /studio/chapters/{id}/publish` (part `publish`). Handlers use the M0 functions of `catalog::api`.

**CT-15** — Refresh pages: all kinds, twice: Handlers for `story_changed`, `chapter_published`, `media.processed` (part `refresh`).

**MD-03** — Process a cover: Job `media.process` (heavy lane) of the part `process`.

**MD-04** — Serve pictures and clean up: Part `serve`: `GET /media/v/…`, daily job `media.orphans`.

**MO-03** — The queue: list, details, claim: `GET /mod/cases`, `GET /mod/cases/{id}`, `/claim`, `/release` (part `queue`).

**MO-04** — Decide a case: `POST /mod/cases/{id}/decide` (part `decide`).

**MO-06** — Cases that open by themselves: Handler for `story_submitted` (part `auto`).

**NT-02** — Tell followers about new chapters: Handler for `chapter_published` and job `notify.new_chapter_batch` (part `fanout`).

**NT-03** — Read notifications: Handlers of the part `inbox`; daily cleanup after 90 days.

**CM-02** — Write, change and delete comments: `POST`, `PATCH`, `DELETE /comments` (part `write`).

**CM-03** — Read comments and counts: `GET` endpoints of the part `read`.

**UI-02** — Story page: Route `/truyen/[story]` extended: head, synopsis, chapter list, same author, same genre.

**UI-11** — Reader: paragraph comments: `ParagraphMarkers`, `CommentSheet`.

**UI-18** — Notifications: Route `/thong-bao`.

**UI-20** — Studio: frame, my stories, story form: Routes `/studio`, `/studio/truyen`, `/studio/truyen/moi`, `/studio/truyen/[id]`; `StudioShell`.

**UI-21** — Studio: cover upload: `CoverUpload`.

**UI-22** — Studio: chapters: Route `/studio/truyen/[id]/chuong`.

**UI-23** — Studio: milestones: Route `/studio/truyen/[id]/moc`.

**UI-25** — Studio: comments: Route `/studio/binh-luan`.

**UI-27** — Studio: publish: `PublishPanel`: check list, number, author's note, preview.

**UI-28** — Moderation queue: Route `/kiem-duyet`.

**UI-06** — Story thread: `StoryThread` in the story page.

**UI-07** — Shelf, follow, rate: `StoryActions`, `RatingInput`.

**UI-09** — Reader: bars, chapter list, next chapter: `ReaderBars`, `ChapterSheet`, end of the chapter.

**UI-14** — Author page: Route `/tac-gia/[author]`.

**CT-05** — Story page data: details, chapter list, thread: Handlers of the part `story_page`: extended `GET /stories/{slug}`, `GET …/chapters`, `GET …/thread`.

**CT-06** — Become an author; author page: Handlers of the part `author`.

**CT-09** — Studio: chapter list, new chapter, order, delete: Handlers of the part `studio_chapters`.

**CT-13** — Milestones of a story: `PUT /studio/stories/{id}/milestones` (part `milestones`).

**CM-04** — Hide and restore comments: `POST /comments/{id}/hide` and `/restore`, bodies of the two facades (part `hide`).

**CM-06** — Follow stories and authors: `PUT` and `DELETE …/follow` for stories and authors (part `follows`).

**CM-07** — Studio: comments on my stories: Handler of the part `inbox`.

**MO-02** — Reports and copyright form: Handlers of the part `reports`.

**MD-02** — Upload a cover: Handlers of the part `upload`.

**NT-04** — Tell authors about decisions: Handler of the part `decisions`.

**PL-10** — Object store on local disk: `LocalStore` behind `ObjectStore`, root `VOCUC_MEDIA_DIR`. `ObjectKey` accepts only `orig/<64 hex>` and `v/<64 hex>/<name>.webp`.

## What to provide
One test with real server, worker, database and browser; a report.

## Maths and design
- Author writes and submits; staff approves; the page is visible; a follower is told; a reader comments on a paragraph; the author edits, and the comment stays; staff hides, and the page is gone.

## File scope (only these paths may change, plus tests and reports/IC-6.md)
- `frontend/e2e/ic-6.spec.ts`
- `frontend/e2e/ic-6/**`
- `reports/IC-6.md`

## Acceptance criteria (each must map to at least one test)
1. Published chapter visible within 5 s, hidden page gone within 20 s.
2. One notification, one audit row per decision.
3. The comment is still at its paragraph after the edit.

## Required tests
- The run described under "Maths and design".

## Spec-specific checks (Definition of Done item 7)
- The report contains the raw numbers and the commit that was tested.

## Out of scope
- New features. A failure becomes an issue for the module that causes it.

## Decisions already made (do not reopen)
- File ownership, parts and slots: docs/RELEASE-1.md §3. A missing signature is `BLOCKED: contract`, never a private workaround.
