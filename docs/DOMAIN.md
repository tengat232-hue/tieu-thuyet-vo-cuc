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

Dependency direction (allowed calls): `catalog → identity`; `library, community → catalog, identity`; `moderation → catalog, community, identity`; `discovery, stats → catalog`; `notify → identity`; every module → `governance` (audit) and `media` (references). No cycles.

## 2. Actors and roles

| Actor | Who | Default role |
|---|---|---|
| Guest | not logged in | — (read public content, send read beacons) |
| Reader | registered | `reader` (writing actions need a verified email) |
| Author | reader who created an author profile | `author` |
| Moderator | staff | `moderator` |
| Admin | staff with policy powers | `admin` |
| Owner | project owner | `owner` — created only by CLI, cannot be edited or removed through the UI |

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
- Deletion anonymizes: handle → `deleted-<short id>`, email removed, comments kept as "Tài khoản đã xóa".

### 3.2 Story (review state)
```
draft ──submit──▶ pending_review ──approve──▶ approved ──hide (mod)──▶ hidden ──restore──▶ approved
  ▲                    │
  └──edit──── rejected ◀┘ (reason required)
any state ──delete──▶ deleted (soft, 30 days) ──purge job──▶ gone
```
- **Trusted authors** (at least one approved story, no active sanction) skip review: `submit` goes straight to `approved`.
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
- One open case per target; new reports on the same target attach to it and raise its priority.
- Case kinds: `story_review` (first story of an author), `content_report` (story, chapter, comment), `user_report`.
- Every decision requires a reason and writes an audit entry.

## 4. Capabilities

| Capability | reader | author | moderator | admin | owner |
|---|---|---|---|---|---|
| `library.manage` (bookshelf, progress, follows) | ✓ | ✓ | ✓ | ✓ | ✓ |
| `comment.create`, `rating.create`, `report.create` ¹ | ✓ | ✓ | ✓ | ✓ | ✓ |
| `author.profile.create` ¹ | ✓ | ✓ | ✓ | ✓ | ✓ |
| `story.create`, `story.manage.own`, `chapter.manage.own`, `media.upload` | | ✓ | ✓ | ✓ | ✓ |
| `comment.hide.own_story` (hide comments on own stories) | | ✓ | ✓ | ✓ | ✓ |
| `moderation.queue.view`, `story.review` | | | ✓ | ✓ | ✓ |
| `story.hide.any`, `chapter.hide.any`, `comment.hide.any` | | | ✓ | ✓ | ✓ |
| `user.suspend` (≤ 30 days) | | | ✓ | ✓ | ✓ |
| `user.ban`, `user.roles.assign` | | | | ✓ | ✓ |
| `role.manage` (edit bundles, except `owner`) | | | | ✓ | ✓ |
| `settings.manage`, `flags.manage`, `ranking.manage` | | | | ✓ | ✓ |
| `audit.view`, `admin.dashboard.view` | | | | ✓ | ✓ |
| `owner.transfer` | | | | | ✓ |

¹ requires a verified email.

Rules:
- Capabilities are checked in the backend on every request; the frontend only hides buttons (`CapabilityGate`).
- **Ownership** is checked in addition to capabilities (`*.own` capabilities apply only to the actor's own stories and chapters).
- Nobody can change their own roles, sanction themselves, or remove the last owner. Admins cannot assign `owner`.
- Holding any capability from the moderator column or above requires 2FA (ADR-024).

## 5. Business rules and limits

Limits are stored in `settings` (admin-editable); the values below are the defaults.

| Rule | Default |
|---|---|
| Story title | 2–120 characters; synopsis 50–3,000 characters |
| Genres per story | 1–2 (from the fixed two-level tree); tags 0–10 (free-form, normalized to slug) |
| Chapter title | 1–150 characters; body 300–50,000 words |
| Cover image | JPG/PNG/WebP, ≤ 5 MB, ≥ 600×900 px, cropped to 2:3 |
| Comment | 1–2,000 characters, plain text; replies one level deep |
| Rating | one per user per story, 1–5, editable; a written review requires having read ≥ 3 chapters |
| New accounts (< 24 h) | comments limited to 5 per hour |
| Read counted | 80% scrolled or 30 s per 1,000 words, once per chapter per day per reader (04-READER §4) |
| Uploads | 20 per day per author; author storage quota 200 MB |
| Scheduled publishing | up to 90 days ahead, 5-minute granularity, Vietnam time |
| Soft delete | 30 days, then purged by a job |

## 6. Future context: monetization (not built in v1)

Designed now so later work fits, created only when built (ADR-023), behind the `monetization` flag:
- **Wallet** per user with an append-only ledger (`coin_transactions`: credit/debit, reason, idempotency key); balance = sum, cached.
- **Chapter pricing**: authors mark chapters as paid from chapter N; readers unlock per chapter (`chapter_unlocks`) or by subscription (`subscriptions`, period, status).
- **Payments** through a `PaymentProvider` port (Vietnamese gateways or international) with webhook verification; never store card data.
- Reader page for a locked chapter shows a preview and the unlock action; locked content is never in cached HTML.
- Author payouts and revenue share are a separate future decision.
