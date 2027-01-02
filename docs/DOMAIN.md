# Domain Model

Status: DRAFT for owner approval. Defines the business modules, their entities, lifecycles, rules and the permission model. The database schema that stores this is in [DATA-MODEL.md](DATA-MODEL.md); the endpoints that expose it are in [API.md](API.md).

## 1. Business modules (bounded contexts)

Each module is one backend crate (ADR-002) and **owns** its tables. Other modules use it only through its public functions or jobs.

| Module | Responsibility | Owns |
|---|---|---|
| `identity` | accounts, credentials, sessions, email verification, password reset, 2FA, roles and capabilities, sanctions enforcement | users, sessions, roles |
| `catalog` | stories, volumes, chapters and revisions, genres, tags, author profiles, publishing and scheduling | stories, chapters |
| `library` | bookshelf (reading / favorites), reading progress, read markers | library entries, progress |
| `community` | comments (story, chapter, paragraph), comment likes, ratings and reviews, story follows | comments, ratings, follows |
| `moderation` | reports, moderation cases (queue), decisions, sanctions | cases, reports, sanctions |
| `governance` | audit log, settings, feature flags | audit log, settings, flags |
| `stats` | read ingestion, deduplication, daily statistics, denormalized counters | stats tables |
| `discovery` | search, rankings, recommendations | snapshots, recommendations |
| `notify` | in-app notifications, email dispatch, preferences | notifications |
| `media` | uploads, image processing, variants | media |

Dependency direction: the authoritative graph, facades and events are in [INTEGRATION.md](INTEGRATION.md) §2 (ADR-035). It adds a top-layer module **`console`** (admin control room, read-only aggregation of stats, moderation and audit data; no tables of its own). No cycles; Cargo enforces it.

## 2. Actors and roles

| Actor | Who | Default role |
|---|---|---|
| Guest | not logged in | — (read public content, send read beacons) |
| Reader | registered | `reader` (writing actions need a verified email) |
| Author | reader who created an author profile | `author` |
| Staff | team member with limited powers | `staff` + one or more capability bundles granted by an admin (seeded: `staff-moderation`, `staff-support`) |
| Admin | full platform control | `admin` |

Exactly four product roles (REQUIREMENTS §2, ADR-030). The project **owner** is an `admin` with `is_owner = true`: created only by CLI, cannot be demoted, sanctioned or deleted through the UI.

## 3. Lifecycles

### 3.1 User account
```
unverified ──verify email──▶ active ──suspend(until)──▶ suspended ──time passes / lift──▶ active
                               │                                      
                               ├──ban──▶ banned ──unban (admin)──▶ active
                               └──delete (self or admin)──▶ deleted (anonymized after 30 days)
```
- `unverified` can read, use the bookshelf and follow; cannot comment, rate, report or publish.
- `suspended`/`banned`: all sessions are revoked; login shows the reason and end time.
- Deletion anonymizes: handle → `deleted-<short id>`, email removed. The texts of the comments are removed; one with replies stays as an empty place. Stories stay under "Tài khoản đã xóa".

### 3.2 Story (review state)
```
draft ──submit──▶ pending_review ──approve──▶ approved ──hide (mod)──▶ hidden ──restore──▶ approved
  ▲                    │
  └──edit──── rejected ◀┘ (reason required)
any state ──delete──▶ deleted (soft, 30 days) ──purge job──▶ gone
```
- Pre-review follows the admin setting `moderation.prereview` (ADR-031): `untrusted` (default) — authors without an approved story wait for review, **trusted authors** (at least one approved story, no active sanction) go straight to `approved`; `all` — every new story waits; `none` — no pre-review, post-moderation by reports.
- Rejection returns the story to the author as `rejected` with the reason shown in Studio.
- `hide` works in every state except `deleted`; `restore` returns to the state before. The full table: `work/specs/CT-02.md`.
- A story is **publicly visible** only when `approved` **and** it has at least one published chapter.
- Separate field `progress`: `ongoing` · `completed` · `hiatus` (author-controlled).

### 3.3 Chapter
```
draft ──publish now──▶ published ──hide (mod)──▶ hidden ──restore──▶ published
  │  └─schedule(at)─▶ scheduled ──time reached (job)──▶ published
  │                        └─unschedule──▶ draft
  └──delete──▶ deleted (soft)
```
- The chapter **number** is assigned at first publish (next free number in the story) and never changes afterwards; drafts can be reordered freely.
- Every save of a published chapter creates a new **revision**; the latest revision is shown. Block IDs survive edits (ADR-008); removed paragraphs keep their comments, reachable from the chapter comment list.
- Publishing triggers `chapter.published` (revalidate, purge CDN, warm pages, then notify followers — ARCHITECTURE §6.1 rule 3).

### 3.4 Comment
`visible ──hide (story author / mod)──▶ hidden ──restore──▶ visible`; `any ──delete (owner / mod)──▶ deleted` (shown as "Bình luận đã bị xóa" if it has replies). Editing allowed for 15 minutes after posting.

### 3.5 Moderation case
```
open ──claim (5-min soft lock)──▶ in_review ──decide──▶ resolved (action taken) | dismissed
```
- One open case per target; new reports on the same target attach to it and move its deadline earlier.
- Case kinds: `story_review` (first story of an author), `content_report` (story, chapter, comment), `user_report`, `copyright` (the public form).
- Every decision writes an audit entry. Rejecting and hiding require a reason.

## 4. Capabilities

| Capability | reader | author | staff-moderation | staff-support | admin |
|---|---|---|---|---|---|
| `library.manage` (bookshelf, progress, bookmarks, follows) | ✓ | ✓ | ✓ | ✓ | ✓ |
| `comment.create`, `rating.create`, `report.create` ¹ ² | ✓ | ✓ | ✓ | ✓ | ✓ |
| `author.profile.create` ¹ | ✓ | ✓ | ✓ | ✓ | ✓ |
| `story.create`, `story.manage.own`, `chapter.manage.own`, `media.upload` | | ✓ | | | ✓ |
| `comment.hide.own_story`, `comment.reply.as_author` | | ✓ | | | ✓ |
| `moderation.queue.view`, `story.review`, `chapter.review` | | | ✓ | | ✓ |
| `story.hide.any`, `chapter.hide.any`, `comment.hide.any` | | | ✓ | | ✓ |
| `user.view`, `user.suspend` (≤ 30 days) | | | ✓ | ✓ | ✓ |
| `content.takedown` (copyright) | | | | | ✓ |
| `user.ban`, `user.roles.assign` | | | | | ✓ |
| `role.manage` (edit bundles) | | | | | ✓ |
| `settings.manage`, `flags.manage`, `ranking.manage`, `announcement.manage` | | | | | ✓ |
| `audit.view`, `admin.dashboard.view` | | | | | ✓ |
| `owner.transfer` | only the owner (admin with `is_owner`) |||||

Staff accounts hold the `staff` role plus the bundles an admin grants; admins can create further bundles. Staff with `admin.dashboard.view` see the same control room with only the panels their capabilities allow.

¹ requires a verified email.
² reserved: a verified Vietnamese phone number will also be required once phone verification is added (Decree 147/2024, ADR-036 — deferred by the owner; not in Release 1).

Rules:
- Capabilities are checked in the backend on every request; the frontend only hides buttons (`CapabilityGate`).
- **Ownership** is checked in addition to capabilities (`*.own` capabilities apply only to the actor's own stories and chapters).
- Nobody can change their own roles or sanction themselves. Only the owner gives or takes the role `admin`, and only the owner suspends, bans or lifts a sanction of an admin (#309). The owner cannot be demoted, sanctioned or deleted; the owner flag moves only through `owner.transfer`.
- Every `staff` and `admin` account requires 2FA (ADR-024); every staff and admin action is audit-logged.

## 5. Business rules and limits

Limits are stored in `settings` (admin-editable); the values below are the defaults.

| Rule | Default |
|---|---|
| Story title | 2–120 characters; synopsis at most 3,000 characters, at least 50 when submitting |
| Genres per story | 1–2 (from the fixed two-level tree); tags 0–10 (free-form, normalized to slug) |
| Tag (hashtag) | written freely by the author; 2–30 characters: letters, digits and spaces; an admin can block a tag for the whole site (owner, 2026-12-27) |
| Chapter title | 1–150 characters; body at most 50,000 words, with a warning below 300 (owner, 2026-12-25) |
| Cover image | JPG/PNG/WebP, ≤ 5 MB, ≥ 600×900 px, cropped to 2:3 |
| Comment | 1–2,000 characters, plain text; replies one level deep |
| Rating | one per user per story, 1–5, editable; a written review requires having read ≥ 3 chapters |
| New accounts (< 24 h) | comments limited to 5 per hour |
| Read counted | M0: 80% scrolled or 30 s per 1,000 words (04-READER §4); Release 1: 80% scrolled and a minimum reading time (ALGORITHMS §6). Once per chapter per day per reader |
| Uploads | bytes, not files (MEDIA §11): novel authors 5 MB per image, 20 MB per DOCX/EPUB, 100 MB per day, 200 MB total; comic authors (Release 2) 10 MB per page, 1 GB per day, 5 GB total |
| Scheduled publishing | up to 90 days ahead, 5-minute granularity, Vietnam time |
| Soft delete | 30 days, then purged by a job |
| Mails | 200 a day (`limits.mails_per_day`); registration and new passwords use at most 80% of it, the rest is for notices. For one person and one purpose 3 an hour and 10 a day (ID-02) |

## 5a. Features added by REQUIREMENTS (2026-12-19)

| Feature | Module | Rules |
|---|---|---|
| Follow authors | community | following an author notifies on new chapters of all their visible stories; story and author follows are de-duplicated in notification fan-out |
| Bookmarks | library | a reader saves chapter + paragraph (+ optional note, ≤ 200 characters); up to 500 per reader |
| Story thread milestones ("Mạch truyện") | catalog | the author marks published chapters as milestones with a short title (≤ 60 characters, ≤ 50 per story); readers see milestones and their own progress on the thread |
| Rankings with movement | discovery | weekly, monthly, all-time by deduplicated reads, plus hot (trending); each entry shows movement against the previous snapshot of the same kind |
| Per-chapter reader heat | stats | reads per chapter and re-reads (logged-in readers reading a chapter they had already read on an earlier day) |
| Author replies | community | replies by the story's author carry an author badge; Studio lists new comments on own stories |
| Announcement banner | governance | one active announcement (text ≤ 200 characters, optional link, start/end time) |
| Copyright takedown | moderation | public request form (claimant, work, URLs, statement) creates a `copyright` case; admin `takedown` hides the content with a legal reason, notifies the author, keeps the record; author counter-notice through support |
| Readers online | stats | distinct viewers active in the last 5 minutes (ADR-032) |

## 6. Future context: monetization (not built in v1)

Designed now so later work fits, created only when built (ADR-023), behind the `monetization` flag:
- **Wallet** per user with an append-only ledger (`coin_transactions`: credit/debit, reason, idempotency key); balance = sum, cached.
- **Chapter pricing**: authors mark chapters as paid from chapter N; readers unlock per chapter (`chapter_unlocks`) or by subscription (`subscriptions`, period, status).
- **Payments** through a `PaymentProvider` port (Vietnamese gateways or international) with webhook verification; never store card data.
- Reader page for a locked chapter shows a preview and the unlock action; locked content is never in cached HTML.
- Author payouts and revenue share are a separate future decision.
