# API Contract (v1)

Status: DRAFT for owner approval. This is the endpoint catalogue for Phase 2. The machine-readable contract is the OpenAPI document generated from the backend (ADR-018); when the two disagree after implementation, OpenAPI wins and this file is updated.

## 1. Conventions

| Topic | Rule |
|---|---|
| Base path | `/api/v1`, same origin as the website (ADR-007) |
| Format | JSON, `camelCase` fields, UTF-8; timestamps ISO 8601 UTC |
| Auth | session cookie `__Host-vc_session` (ADR-006); no tokens in URLs or localStorage |
| CSRF | every `POST/PUT/PATCH/DELETE` needs header `X-CSRF-Token` matching cookie `__Host-vc_csrf`, and an allowed `Origin` |
| Errors | `{"error": {"code": "story.not_found", "message": "...", "requestId": "..."}}`; `code` is stable and maps to Vietnamese text in the frontend dictionary; `message` is English for logs |
| Validation errors | `422` with `error.fields: {"title": "too_short"}`. Reasons: `required`, `too_short`, `too_long`, `too_small`, `too_large`, `too_many`, `duplicate`, `not_allowed`, `invalid`. A place in a list: `"3.title"` |
| Errors with data | `error.details`, only for these codes: `request.version_conflict` 412 → `{current}`, the resource as `GET` answers it; a case that somebody else has claimed, 409 → `{displayName, until}`; `auth.suspended` 403 → `{reason, until}`; `auth.banned` 403 → `{reason}`. Never logged |
| Pagination | cursor only: `?cursor=&limit=` (default 20, max 50) → `{items: [...], nextCursor: "..." \| null}`. No offsets, no "export all" (SECURITY.md §3) |
| Idempotency | `Idempotency-Key` header accepted on create endpoints (stories, chapters, comments, reports, uploads); repeats within 24 h return the first response. Only a success is stored; after an error the same key runs again |
| Concurrency | editable resources return `ETag`; updates send `If-Match` → `412` on conflict (e.g. chapter edited in two tabs) |
| Request IDs | `X-Request-ID` echoed or generated; included in logs and error bodies |
| Body limits | 64 KB; beacons 1 KB; a draft or chapter 512 KB; a cover 5 MB; an import 20 MB (classes in PL-02) |

### Access levels
`public` anyone · `session` logged in · `verified` logged in with verified email · `cap:<x>` requires capability (DOMAIN.md §4) · `own` ownership checked in addition · `2fa` a code was accepted in this session · `2fa-fresh` a code was accepted at most 10 minutes ago.

`cap:comment.create`, `cap:rating.create`, `cap:report.create` and `cap:author.profile.create` include `verified`. Every staff and admin capability includes `2fa`. **Every change below `/admin/` needs `2fa-fresh`**, also where a row below says only `2fa`.

### Rate limit classes (in-process, per IP and per account — SECURITY.md §3)
| Class | Per IP | Per account | Used by |
|---|---|---|---|
| `read` | 600/min | 300/min | every `GET` that no other row names. Not per IP for pages that the web container renders |
| `auth` | 10/min | 5/min | login, register, reset, verify, 2FA, leaving, copyright form |
| `write` | 120/min | 30/min (comments of accounts < 24 h old: 5/h, CM-01) | comments, ratings, follows, library, reports |
| `studio` | 480/min | 120/min | everything below `/studio/` |
| `upload` | 100/day | 20/day | media |
| `beacon` | 6,000/min | 120/min | read beacons, presence, progress |
| `staff` | 600/min | 300/min | everything below `/mod/` and `/admin/` |

The class of a route follows from method and path (`rate_class`, PL-02), which also gives the bursts. Where a row below says something else, PL-02 wins.

### Cache policy (response headers)
`pub-60` = `public, s-maxage=60, stale-while-revalidate=300` · `pub-30` = `public, s-maxage=30` · `priv` = `private, no-store`. Public endpoints are mostly consumed by Next.js on the server; cached HTML is what readers receive.

## 2. Endpoints

`A` = writes an audit log entry. **R2** = Release 2: the route is not declared in Release 1. For Release 1 the exact bodies and answers are the tables of `work/specs/CN-01.md`, `CN-02.md` and `CN-03.md`; where a note below says something else, they win.

### identity
| Method & path | Access | Rate | Cache | Notes |
|---|---|---|---|---|
| `POST /auth/register` | public | auth | priv | email, password, handle, Turnstile token; sends verification email |
| `POST /auth/login` | public | auth | priv | email + password (+ Turnstile after 3 failures); returns `{mfaRequired}` for 2FA accounts |
| `POST /auth/login/2fa` | public | auth | priv | TOTP code completes a pending login |
| `POST /auth/logout` | session | write | priv | deletes the session |
| ~~`POST /me/phone` · `POST /me/phone/verify`~~ | — | — | — | **deferred** (ADR-036): phone OTP, added when the owner forms a company |
| `GET /auth/csrf` | public | read | priv | sets/refreshes the CSRF cookie |
| `POST /auth/verify-email` | public | auth | priv | `{token, password?}`; needs a session of the account or its password (#301) |
| `POST /auth/verify-email/resend` | session | auth | priv | |
| `POST /auth/password-reset` | public | auth | priv | always 202 (no account enumeration) |
| `POST /auth/password-reset/confirm` | public | auth | priv | revokes all sessions |
| `POST /auth/reauth` | session | auth | priv | 2FA code or recovery code → refreshes `mfa_at`; never a password (#300) |
| `GET /me` | session | read | priv | profile, roles, capabilities, flags relevant to UI |
| `PATCH /me` | session | write | priv | display name, bio, avatar media id |
| `POST /me/password` | session | auth | priv | revokes other sessions |
| **R2** `GET /me/sessions` · `DELETE /me/sessions/{id}` · `DELETE /me/sessions` | session | write | priv | list, revoke one, revoke all others |
| `POST /me/2fa/setup` · `POST /me/2fa/enable` · `POST /me/2fa/disable` | verified; password or code in the body | auth | priv | password for setup and disable; TOTP; recovery codes shown once |
| `DELETE /me` | session; password and, with 2FA, the code in the body | auth | priv | account deletion (DOMAIN §3.1) |

### catalog — public
| Method & path | Access | Rate | Cache | Notes |
|---|---|---|---|---|
| `GET /stories` | public | read | pub-60 | filters: `genre`, `tag`, `progress`, `length`, `sort` (updated, reads, rating, new). Until CT-01: the 20 stories updated last as `{items}`, no parameters (M0-35) |
| `GET /stories/{slug}` | public | read | pub-60 | 301-style `redirect` field for old slugs; 404 / 410 for hidden |
| `GET /stories/{slug}/chapters` | public | read | pub-60 | metadata only (number, title, publishedAt, wordCount), grouped by volume |
| `GET /stories/{slug}/chapters/{number}` | public | read | pub-60 | latest revision blocks + prev/next numbers; one chapter per request |
| `GET /genres` | public | read | pub-60 | tree with story counts |
| `GET /tags/popular` | public | read | pub-60 | |
| `GET /authors/{handle}` | public | read | pub-60 | profile + visible stories |

### catalog — Studio
| Method & path | Access | Rate | Cache | Notes |
|---|---|---|---|---|
| `POST /studio/author-profile` | verified, cap:author.profile.create | studio | priv | grants `author` role |
| `GET /studio/stories` · `POST /studio/stories` | cap:story.create | studio | priv | |
| `GET /studio/stories/{id}` · `PATCH /studio/stories/{id}` · `DELETE /studio/stories/{id}` | cap:story.manage.own, own | studio | priv | ETag/If-Match |
| `POST /studio/stories/{id}/submit` | cap:story.manage.own, own | studio | priv | → pending_review or approved, per `moderation.prereview` (ADR-031) |
| `GET /studio/stories/{id}/chapters` · `POST /studio/stories/{id}/chapters` | cap:chapter.manage.own, own | studio | priv | |
| `PUT /studio/stories/{id}/chapters/order` | cap:chapter.manage.own, own | studio | priv | drafts only |
| `GET /studio/chapters/{id}` · `PATCH /studio/chapters/{id}` | cap:chapter.manage.own, own | studio | priv | autosave; block document validated; ETag |
| `POST /studio/chapters/{id}/publish` | cap:chapter.manage.own, own | studio | priv | now; `{at?}` for a scheduled time is **R2**. Review is per story, never per chapter |
| **R2** `POST /studio/chapters/{id}/unschedule` | cap:chapter.manage.own, own | studio | priv | |
| `DELETE /studio/chapters/{id}` | cap:chapter.manage.own, own | studio | priv | |
| `POST /studio/stories/{id}/import` · `GET /studio/imports/{importId}` · `GET /studio/stories/{id}/export` | cap:chapter.manage.own, own | studio | priv | MD-02 |
| `GET /studio/stats` | cap:story.create | studio | priv | `?storyId&range=7d\|30d\|90d` |
| `GET /studio/comments` | cap:story.create | studio | priv | new comments on own stories; replies use `POST /comments` (author badge set by server) |
| `PUT /studio/stories/{id}/milestones` | cap:story.manage.own, own | studio | priv | full list `[{chapterId, title}]` ≤ 50, published chapters only |

### media
| Method & path | Access | Rate | Cache | Notes |
|---|---|---|---|---|
| `POST /media` | cap:media.upload (avatars: verified) | upload | priv | raw bytes with `Content-Length` and `X-Content-SHA256`; type sniffed, size checked; `202 {id}` then processed by worker |
| `GET /media/{id}` | session, own | read | priv | processing state and variant URLs |

### library
| Method & path | Access | Rate | Cache | Notes |
|---|---|---|---|---|
| `GET /me/library` | session | read | priv | `?shelf=reading\|favorite\|history` |
| `PUT /me/library/{storyId}` · `DELETE /me/library/{storyId}` | session | write | priv | `{inReading?, isFavorite?}` |
| `PUT /me/progress/{storyId}` | session | beacon | priv | `{chapterNumber, paragraphId}`; at most every 60 s per reader (04-READER §4) |
| `POST /me/progress/merge` | session | write | priv | merges guest progress after login (newest wins) |
| `GET /me/story-state/{storyId}` | session | read | priv | **the one personal call per story page**: shelf flags, follow, my rating, progress, read bitmap (ARCHITECTURE §6.1 rule 4) |
| `GET /me/library?q&sort=recent\|nearly_finished\|title&cursor` | session | read | priv | full library grid, server-side search/sort; `GET /me/library/recent` = living shelf (5) |
| `GET /me/bookmarks` (read) · `POST /me/bookmarks` · `DELETE /me/bookmarks/{id}` | session | write | priv | `{chapterId, paragraphId?, note?}` |

### community
| Method & path | Access | Rate | Cache | Notes |
|---|---|---|---|---|
| `GET /stories/{slug}/comments` | public | read | pub-30 | story-level, `sort=top\|new` |
| `GET /chapters/{id}/comments` | public | read | pub-30 | `?paragraphId=` for paragraph threads |
| `GET /chapters/{id}/comment-counts` | public | read | pub-30 | map paragraphId → count (shared, cacheable) |
| `GET /comments/{id}/replies` | public | read | pub-30 | |
| `POST /comments` | verified, cap:comment.create | write | priv | `{storyId, chapterId?, paragraphId?, parentId?, body}`; `isSpoiler` is **R2** |
| `PATCH /comments/{id}` | session, own | write | priv | within 15 min |
| `DELETE /comments/{id}` | session, own **or** cap:comment.hide.any | write | priv | A when not own |
| `POST /comments/{id}/hide` · `/restore` | cap:comment.hide.own_story (own story) or cap:comment.hide.any | write | priv | A |
| **R2** `PUT /comments/{id}/like` · `DELETE /comments/{id}/like` | verified | write | priv | idempotent |
| **R2** `GET /stories/{slug}/reviews` | public | read | pub-60 | |
| `PUT /stories/{id}/rating` · `DELETE /stories/{id}/rating` | verified, cap:rating.create | write | priv | score only; review texts are **R2** |
| `PUT /stories/{id}/follow` · `DELETE /stories/{id}/follow` | session | write | priv | |
| `PUT /authors/{id}/follow` · `DELETE /authors/{id}/follow` | session | write | priv | |
| `GET /authors/{id}/follow` | session | read | priv | own follow state for the author page |
| `POST /reports` | verified, cap:report.create | write | priv | `{targetType, targetId, reason, details}` → attaches to case |

### stats
| Method & path | Access | Rate | Cache | Notes |
|---|---|---|---|---|
| `POST /reads` | public | beacon | priv | `{chapterId, ms, scrollPct}`; sent with `sendBeacon`; 204 always (never reveals dedupe) |
| `POST /presence` | public | beacon | priv | heartbeat every 60 s while a chapter is visible; 204 (ADR-032) |

### discovery
| Method & path | Access | Rate | Cache | Notes |
|---|---|---|---|---|
| `GET /search` | public | read | pub-30 | `?q&genre&progress&sort&cursor&limit`; one wrong letter is corrected and named in `didYouMean` |
| `GET /search/suggest` | public | read | pub-30 | the 8 best stories by the words of their titles, no authors; `q` ≥ 2 letters, else an empty list |
| `GET /rankings/{kind}` | public | read | pub-60 | hot, weekly, monthly, all_time, new (top_rated: **R2**); each entry has `movement` (+n / −n / new) |
| `GET /stories/{slug}/thread` | public | read | pub-60 | "Mạch truyện": chapter count, milestones; personal progress comes from `story-state` |
| `GET /announcement` | public | read | pub-60 | active banner or 204 |
| `POST /takedown-requests` | public + Captcha | auth | priv | copyright form → moderation case `copyright` |
| **R2** `GET /stories/{slug}/recommendations` | public | read | pub-60 | |

### notify
| Method & path | Access | Rate | Cache | Notes |
|---|---|---|---|---|
| `GET /me/notifications` · `GET /me/notifications/unread-count` | session | read | priv | |
| `POST /me/notifications/read` | session | write | priv | `{ids}` or `{upTo}` |
| **R2** `GET /me/notification-prefs` · `PUT /me/notification-prefs` | session | write | priv | |

### moderation (staff)
| Method & path | Access | Rate | Cache | Notes |
|---|---|---|---|---|
| `GET /mod/cases` | cap:moderation.queue.view, 2fa | staff | priv | `?kind&state&cursor` |
| `GET /mod/cases/{id}` | cap:moderation.queue.view, 2fa | staff | priv | target preview, reports, author history |
| `POST /mod/cases/{id}/claim` · `/release` | cap:moderation.queue.view, 2fa | staff | priv | 5-min soft lock |
| `POST /mod/cases/{id}/decide` | capability matching the action, 2fa | staff | priv | `{token, contentVersion, action, reason?, note?}` — A |

### admin
| Method & path | Access | Rate | Cache | Notes |
|---|---|---|---|---|
| `GET /admin/kpis` | cap:admin.dashboard.view, 2fa | staff | priv | readers online, reads today, new chapters today, pending cases; polled every 15 s (ADR-032) |
| `GET /admin/reads-24h` · `GET /admin/activity?after=` | cap:admin.dashboard.view, 2fa | staff | priv | chart series; activity feed from audit + domain events |
| `GET /admin/unusual` | cap:admin.dashboard.view, 2fa | staff | priv | ALGORITHMS-R1 §9 |
| `PUT /admin/announcement` · `DELETE /admin/announcement` | cap:announcement.manage, 2fa | staff | priv | A |
| `POST /admin/takedowns` | cap:content.takedown, 2fa | staff | priv | `{caseId, targetType, targetId, legalReason}` — A |
| `GET /admin/users` · `GET /admin/users/{id}` · `GET /admin/users/{id}/sanctions` | cap:user.view, 2fa | staff | priv | search by the start of the handle or by the complete e-mail address |
| `POST /admin/users/{id}/sanctions` · `DELETE /admin/sanctions/{id}` | cap:user.suspend (≤ 30 days) / cap:user.ban, 2fa | staff | priv | A |
| `PUT /admin/users/{id}/roles` | cap:user.roles.assign, 2fa | staff | priv | A; roles + staff bundles; never self, never the owner |
| **R2** `GET /admin/roles` · `PUT /admin/roles/{key}` | cap:role.manage, 2fa | staff | priv | A; system roles' core capabilities read-only |
| `GET /admin/settings` · `PUT /admin/settings/{key}` | cap:settings.manage, 2fa | staff | priv | A |
| **R2** `POST /admin/rankings/preview` | cap:ranking.manage, 2fa | staff | priv | top 10 with proposed weights |
| `GET /admin/flags` · `PUT /admin/flags/{key}` | cap:flags.manage, 2fa | staff | priv | A |
| `GET /admin/audit` | cap:audit.view, 2fa | staff | priv | filters: actor, action, target, date; no bulk export |

### operations (not public)
| Method & path | Access | Notes |
|---|---|---|
| `GET /health/live` · `GET /health/ready` | internal network | ready = database reachable + migrations at expected version |
| `GET /metrics` | internal network | Prometheus text format, for future use |

nginx blocks `/api/v1/health*` and `/api/v1/metrics` from the internet. The Next.js revalidation endpoint (`/api/revalidate`, shared secret) belongs to the frontend and is called only by the worker over the internal network.
