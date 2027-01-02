# Integration design: how modules fit together

Status: APPROVED by the owner 2026-12-19 (ADR-035). Changes follow §10.

This document is the **contract layer** between modules. Each module is built by a different agent that never reads the others' code (AGENTS.md §2), so every connection point must be written down here **before** either side is built: contract first, implementation second.

It covers:
- the four ways modules may connect;
- the dependency graph;
- the shared kernel;
- the module plug-in interface (composition root);
- facades;
- events;
- transactions;
- the frontend–backend contract;
- integration testing and checkpoints;
- how contracts change.

## 1. The four connection channels (and nothing else)

| # | Channel | Used for | Timing | Contract lives in |
|---|---|---|---|---|
| 1 | **Facade call** (Rust function in another module's `api` module) | reads across modules; commands that must be atomic with the caller's change | synchronous, in the caller's transaction | §5 here, then the provider's report (Interface section) |
| 2 | **Domain event** via the transactional outbox (`jobs` table) | side effects in other modules that don't need to be atomic: notifications, stats, page revalidation, anonymisation | asynchronous, at least once | §6 here plus golden JSON files in `backend/contracts/events/` |
| 3 | **HTTP API** `/api/v1` | frontend ↔ backend | synchronous | generated `backend/openapi.json` (§8) |
| 4 | **Port** (`platform` trait) | anything outside PostgreSQL: storage, mail, cache, CDN, Next.js revalidation | synchronous | BACKEND.md §1, ARCHITECTURE §10 |

Forbidden:
- reading or writing another module's tables;
- calling another module's internals (`app`, `domain`, `infra`, `http`);
- shared mutable statics;
- the frontend calling the backend in any way other than through the generated client;
- modules calling HTTP endpoints of their own backend.

## 2. Dependency graph

Layers run from bottom to top. A module may depend only on modules in **lower layers** or listed explicitly in the table. Cargo enforces this: crate dependencies cannot form cycles, so a forbidden dependency fails to compile, and CI also compares `cargo metadata` with this table (§9).

```
L8  server (composition root: wiring, router, CLI)              → everything
L7  console (admin control room: read-only aggregation)
L6  moderation        discovery        notify   (notify → moderation only)
L5  library           community        stats   (stats → library, community only)
L4  catalog
L3  media
L2  identity
L1  governance (audit, settings, flags, announcement)
L0  platform (db, jobs, events, ports, config, telemetry)  ·  kernel (pure shared types)
```

The table below is authoritative; layers are a reading aid.

| Module | May depend on (facades) | Consumes events from |
|---|---|---|
| `governance` | — | — |
| `identity` | governance | — |
| `media` | identity, governance | identity (`user_deleted`) |
| `catalog` | identity, media, governance | media (`processed`) |
| `library` | catalog, identity | identity (`user_deleted`) |
| `community` | catalog, identity, governance | identity (`user_deleted`) |
| `stats` | catalog, library, community | community (`comment_created`, `followed`, `rating_changed`) |
| `discovery` | catalog, stats, identity | — (reads snapshots via facades on schedule) |
| `notify` | identity, catalog, community, moderation | catalog (`chapter_published`), moderation (`decision_made`), identity (`user_deleted`), community (`comment_created`, Release 2) |
| `moderation` | catalog, community, identity, governance | catalog (`story_submitted`, `chapter_published`) |
| `console` | stats, moderation, catalog, governance, identity | — (polled by the control room, ADR-032) |

This replaces the one-line dependency list in DOMAIN.md §1. Changes against that list:
- `stats → library, community`;
- `notify → catalog, community, moderation` (moderation never depends on notify; decisions reach authors as events);
- `media → identity, governance`;
- `discovery → stats, identity`;
- a new top-layer module **`console`** owns the control-room endpoints (`/admin/kpis`, `/admin/reads-24h`, `/admin/activity`). Aggregating stats, moderation and audit data from `governance` would have created a cycle.

All modules use `kernel` and `platform`.

**Rule of direction:** a consumer depends on the producer of the events it consumes. A producer never knows its consumers; subscriptions are declared by consumers (§4), with the producer's constant, for example `UserDeletedV1::KIND`, never with the name as a string: the architecture test takes a foreign `schema.name` for SQL (#236).

## 3. Kernel: the shared contract (frozen first, in M0-02)

Every module depends on these types, so they are designed once, reviewed by the owner, and changed only additively.

| Item | Definition |
|---|---|
| IDs | `UserId`, `StoryId`, `ChapterId`, `RevisionId`, `CommentId`, `MediaId`, `CaseId`, `NotificationId`: newtypes over UUIDv7, with serde as strings and SQLx encode/decode. `ParagraphId` is the short stable block id of ADR-008 (string ≤ 12 chars) |
| `Timestamp` | UTC instant (`time::OffsetDateTime`, always UTC); serialized ISO 8601 |
| `Clock` | trait `now() -> Timestamp`; real and fixed implementations (tests never sleep) |
| `Actor` | `Guest { device: Option<DeviceKey> }` or `User { id, roles, capabilities: CapabilitySet, verified, mfa_at, is_owner }` |
| `Capability` | enum of all capabilities in DOMAIN.md §4; `CapabilitySet` bitset |
| `Ctx` | `{ actor: Actor, request_id: RequestId, now: Timestamp }`, passed to every use case and facade command |
| `AppError` | `{ code: ErrorCode, status: u16, fields: Option<FieldErrors>, source: Option<anyhow::Error> }`; `ErrorCode` is a `&'static str` of the form `<module>.<reason>` (e.g. `catalog.story_not_found`) |
| Pagination | `Cursor` (opaque, base64 JSON), `PageRequest { cursor, limit ≤ 50 }`, `Page<T> { items, next_cursor }` |
| Validation | lengths in characters (not bytes), slug rules, Vietnamese-aware normalisation (`unaccent` + lowercase) shared with search |
| `BlockDocument` | ADR-008 document type, its validation (types, marks, unique ids, ≤ 1 MB) and `paragraph_ids()` |
| `CacheTag` | constructors for every cache tag (§8.3), so backend and frontend use one list |
| `Event` trait | `const KIND: &'static str` (e.g. `"catalog.chapter_published.v1"`), `Serialize + DeserializeOwned` |

`kernel` contains no I/O, no async runtime, no database or HTTP types beyond the SQLx encode/decode derives.

## 4. Module plug-in interface (composition root)

Each module crate exposes **one** constructor that `server` calls; this is the only way a module enters the running system.

```rust
// platform::module
pub struct ModuleDef {
    pub name: &'static str,                       // "catalog"
    pub routes: fn(Router<AppState>) -> Router<AppState>,
    pub openapi: fn() -> utoipa::openapi::OpenApi, // merged into backend/openapi.json
    pub jobs: &'static [JobHandlerDef],           // own job kinds (e.g. "catalog.revalidate_pages")
    pub subscriptions: &'static [SubscriptionDef],// event kind → handler (consumer side)
    pub schedules: &'static [ScheduleDef],        // periodic jobs (cron in UTC, dedupe per slot)
    pub error_codes: &'static [ErrorCode],        // checked against the frontend dictionary
}

// platform::state: shared by all handlers
pub struct AppState { pub db: Db, pub ports: Ports, pub config: Arc<Config>, pub clock: Arc<dyn Clock> }
```

`server` builds the system from a list, so adding a module is one line:

```rust
let modules = [governance::module(), identity::module(), media::module(), catalog::module(),
               library::module(), community::module(), stats::module(), discovery::module(),
               notify::module(), moderation::module()];
```

It then:
1. merges routes under `/api/v1`;
2. merges OpenAPI;
3. builds the job registry: own jobs plus an **event subscription table** (event kind → list of handler job kinds);
4. registers schedules;
5. collects error codes.

Startup fails if two modules register the same route, job kind or error code.

Inside a module crate the visibility is fixed:
- `pub mod api` holds facade functions and facade types, event payload types and the `module()` constructor.
- Everything else is `pub(crate)`.

## 5. Facades

### 5.1 Conventions

| Rule | Detail |
|---|---|
| Location | `crates/modules/<m>/src/api/` only |
| Signature | queries: `async fn x(conn: &mut PgConnection, …) -> Result<T, AppError>`; commands: `async fn x(conn: &mut PgConnection, ctx: &Ctx, …) -> Result<T, AppError>` |
| Connection | the caller passes a pooled connection or its open transaction (`&mut *tx`); facades **never** begin, commit or roll back |
| Types | dedicated facade DTOs (`StoryRef`, `ChapterRef`, …): never domain entities, never DB rows, never HTTP DTOs |
| Authorization | the entry use case checks the actor's capability; facade commands **re-check** the capability and ownership they need (cheap, in memory: defence in depth) |
| Audit | written once, by the entry use case that handles the actor's request, in the same transaction. Facade commands do not write audit entries |
| Lists | batched inputs (`&[StoryId]`), bounded or paginated outputs; no "load everything" |
| Evolution | additive only: new optional fields and new functions. An incompatible change means a new function (`…_v2`), migration of callers, then removal (§10) |
| Errors | each module's codes are listed in its `ModuleDef.error_codes` |

### 5.2 Catalogue (Release 1)

Signatures below omit `conn`/`ctx` for brevity: queries take `conn`, commands take `conn, ctx`. **M0** marks what the walking skeleton builds.

| Module | Facade | Used by |
|---|---|---|
| governance | `audit::record(entry: AuditEntry)` · `settings::get<T>(key) -> T` (cached 30 s) · `flags::enabled(key) -> bool` · `announcement::active() -> Option<Announcement>` | all |
| identity | `actor_from_session(token: &SessionToken) -> Actor` (used by `server` middleware) · `users_public(ids: &[UserId]) -> Vec<UserPublic{id, handle, display_name, avatar_media_id}>` (callers resolve avatars through media, so identity never depends on media) · `is_active(id) -> bool` | server, catalog, community, notify, moderation |
| media | `attach(media: MediaId, owner: UserId, purpose: MediaPurpose) -> MediaRef` · `variants(ids: &[MediaId]) -> Vec<MediaVariants{s, m, l}>` | catalog |
| catalog | **M0:** `public_story_by_slug(slug) -> Option<PublicStory>` · `public_chapter(story: StoryId, number: u32) -> Option<PublicChapter>` · `story_refs(ids: &[StoryId]) -> Vec<StoryRef{id, slug, title, author_id, visible}>` · `chapter_refs(ids: &[ChapterId]) -> Vec<ChapterRef{id, story_id, number, visible}>` · `public_paths(story: StoryId, chapter: Option<u32>) -> Vec<String>` (URLs for warm-up) | stats, library, community, notify, moderation, discovery |
| catalog | `paragraph_exists(chapter, paragraph: &ParagraphId) -> bool` · `author_refs(ids: &[UserId]) -> Vec<AuthorRef{user_id, pen_name}>` · `hot_inputs() -> Vec<HotInput>` · `stories_of_author(author: UserId, page) -> Page<StoryRef>` · `search(q: SearchQuery) -> Page<StoryHit>` (Postgres FTS lives with the table, see §5.3) · `list_stories(filter: ListFilter, sort, page) -> Page<StoryCard>` | community, discovery, notify |
| catalog (commands) | `apply_counter_deltas(deltas: &[StoryCounterDelta])` (§5.3; hot weights and their time in the same delta, CM-02) · `change_author_followers(deltas: &[(UserId, i32)])` · `approve_story(id)` · `reject_story(id, reason)` · `hide(target: ContentRef, reason)` · `restore(target)` · `takedown(target, legal_reason) -> Vec<StoryId>` (the other stories that lost their cover) | stats, community, moderation |
| library | `mark_read(batch: &[ReadMark{user, story, chapter_number}]) -> Vec<bool /*already read*/>` · `story_state(user, story) -> StoryState` | stats, server (personal story state) |
| community | `story_followers(story, page) -> Page<UserId>` · `author_followers(author, page) -> Page<UserId>` · `comment_refs(ids) -> Vec<CommentRef>` · `story_facts(stories: &[StoryId]) -> Vec<StoryFacts>` (the real counts, for the nightly check of stats) · command `hide_comment(id, reason)` / `restore_comment(id)` | notify, moderation |
| stats | **M0:** `ingest_read(read: ReadBeacon)` (in-memory, no conn) · `readers_online() -> u32` · `reads_today() -> u64` · `daily_story_stats(stories: &[StoryId], range) -> Vec<StoryDaily>` · `chapter_heat(story) -> Vec<ChapterHeat{number, reads, rereads}>` | discovery, console, catalog Studio stats endpoint via server ¹ |
| discovery | — (top of graph; only HTTP) | — |
| notify | — (consumes events only) | — |
| moderation | `open_case_count() -> CaseCounts` · `recent_decisions(after) -> Vec<DecisionSummary>` | console |
| governance (extra) | `audit::recent(after: Option<AuditCursor>, limit) -> Vec<AuditSummary>` (activity feed) | console |

¹ Studio statistics (`GET /studio/stats`) need stats data, but catalog cannot depend on stats (stats → catalog). The endpoint therefore lives in **stats**: it checks ownership through `catalog::api::stories_of_author`.

### 5.3 Ownership conflicts resolved here

| Earlier wording | Problem | Resolution |
|---|---|---|
| DATA-MODEL §5: "counters on `stories` written by stats/community jobs" | two modules writing catalog's table | the counter columns stay on `stories` (owned by catalog); stats and community change them **only** through `catalog::api::apply_counter_deltas`, in batches |
| DATA-MODEL §6: "search uses `stories.search`" from discovery | discovery reading catalog's table | `catalog::api::search` runs the FTS query; discovery owns the HTTP endpoint, suggestions, ranking and recommendation logic. A future external index (Meilisearch) is fed by discovery from `catalog.story_changed` events |
| Notifications for followers of authors and stories | notify needed community's tables | notify pages through `community::api::story_followers` / `author_followers` |

## 6. Domain events

### 6.1 Rules

- **An event is a fact in the past tense,** emitted by the module that owns the change, in the **same transaction** as the change: `platform::events::emit(conn, &ChapterPublishedV1 { … })`.
- **Fan-out:** `emit` inserts one job per subscribed handler, using the subscription table built at startup (§4), so each consumer retries independently.
- **Envelope:** job `kind` = handler kind; `payload` = `{ "event": "<KIND>", "eventId": "<uuidv7>", "occurredAt": "<ts>", "data": { … } }`.
- **Payload:** ids plus the few facts needed for routing. Consumers re-read the current state through facades and must not trust mutable fields in old events.
- **Dedupe key of a job:** it names **one event or one time slot** (`event id`, `schedule:slot`). A key such as "refresh story X" is not allowed: a request that arrives while such a job is already running is dropped, and its change is never processed (#127).
- **Delivery:** at least once, with no ordering guarantee. Handlers are idempotent: they use `eventId` as the dedupe key, or design natural idempotency.
- **Versioning:** the kind ends with `.vN`. An incompatible change creates `.vN+1`; the producer emits both until every consumer has moved; then the old one is removed.
- **Golden files:** every event has `backend/contracts/events/<kind>.json`. The producer's test asserts that its serialization equals the file, and each consumer's test deserializes the file (§9).

### 6.2 Event catalogue (Release 1)

| Event kind | Producer | Data | Consumers → effect |
|---|---|---|---|
| `catalog.chapter_published.v1` **(M0)** | catalog | `storyId, chapterId, number, authorId` | catalog → revalidate + purge + warm pages; notify → follower fan-out (`notify.new_chapter_batch` jobs, 1,000 users each, spread over 1–2 min); moderation → pre-review case or AI pre-screen when the policy requires it |
| `catalog.story_submitted.v1` | catalog | `storyId, authorId, needsReview` | moderation → open `story_review` case when `needsReview` |
| `catalog.story_changed.v1` | catalog | `storyId, change: chapter\|card\|lists\|title\|slug\|visibility, chapterId?, oldGenreIds, oldTagIds` (`chapter`: a published chapter was edited; `card`: cover, synopsis, progress, milestones; `lists`: genres, tags) | catalog → revalidate story, listing pages |
| `media.processed.v1` | media | `mediaId, ownerId, purpose` | catalog → revalidate the story whose cover it is |
| `community.comment_created.v1` | community | `commentId, storyId, chapterId?, paragraphId?, parentId?, authorId, isAuthorReply` | stats → daily `new_comments` and comment counter delta (a comment hidden or shown again: `community.comment_visibility.v1`, CN-03); notify → reply notification (Release 2) |
| `community.followed.v1` | community | `targetType: story\|author, targetId, userId, followed: bool` | stats → `new_follows` (first follow of a story only), follower counter delta |
| `community.rating_changed.v1` | community | `storyId, userId, old?, new?` | stats → rating aggregate delta |
| `moderation.decision_made.v1` | moderation | `caseId, targetType, targetId, action, reasonCode?, affectedUserId?` | notify → inform the author (rejection with reason, hide, takedown) |
| `identity.user_deleted.v1` | identity | `userId` | library, community, media, notify → delete or anonymise that user's personal data (SECURITY §8) |
| `identity.user_sanctioned.v1` | identity | `userId, kind, until?` | — (sessions are revoked synchronously inside identity); reserved for Release 2 consumers |

Own-module jobs (not events, not subscribable): `catalog.revalidate_pages`, `notify.new_chapter_batch`, `notify.email_send`, `media.process`, `discovery.rankings_compute`, `stats.rollup`, `stats.partition`, `stats.check_counters`, housekeeping (BACKEND §5 keeps the schedule table). **Read beacons are neither:** they are aggregated in memory and flushed every 60 s (ADR-011).

## 7. Transactions and consistency

1. **One transaction per use case,** opened by the entry use case. Facade commands, `emit` and `audit::record` all run inside it, so a change, its audit entry and its events commit or fail together. No distributed transactions exist or are needed.
2. **Choosing between the two channels:** if module B's change must be atomic with A's, A calls B's facade command (for example, moderation approving a story: case resolution, story state and audit together). If not, A emits an event and B reacts (for example, notifications).
3. **Public pages are eventually consistent** with writes: they update after the revalidation job, typically within seconds. Studio, account and staff screens read the API directly and see their own writes immediately.
4. **Counters are eventually consistent** (batched deltas). Rankings come from snapshots and are never computed on a reader's request.
5. **Concurrency:** editable resources use ETags (API.md §1). Moderation cases use a soft lock (`claim`). Counter deltas are commutative, so order does not matter.

## 8. Frontend ↔ backend contract

### 8.1 API types
- **Contract source:** each module's handlers carry `utoipa` annotations. `vocuc openapi` writes the merged `backend/openapi.json`, which is committed.
- **TypeScript types:** `pnpm gen:api` generates `frontend/src/lib/api/schema.ts` with openapi-typescript. `serverApi` and `browserApi` use only these types.
- **CI drift check on both sides:** regenerating either file must produce no diff, otherwise the PR fails (`just check-drift`, in the `frontend` job of every PR).
- **A backend module that changes `backend/openapi.json` or adds an error code** also runs `pnpm gen:api` and adds the Vietnamese text. Its spec lists `frontend/src/lib/api/schema.ts` and `frontend/src/i18n/vi.ts` in the File scope.

### 8.2 Errors
- **Envelope:** API.md §1.
- **Error codes:** every code in any `ModuleDef.error_codes` must have a Vietnamese text in `frontend/src/i18n/vi.ts`. A CI test compares the exported code list (`vocuc error-codes --json`) with the dictionary keys.

### 8.3 Cache tags and URLs (backend worker ↔ Next.js)
Tags use **ids, never slugs**, because slugs can change. They are built only through `kernel::CacheTag`, and the list is exported (`vocuc cache-tags --json`) for a CI comparison with `frontend/src/lib/cache-tags.ts`:

| Tag | Covers |
|---|---|
| `story:{storyId}` | story detail page and its "Mạch truyện" thread |
| `chapter:{chapterId}` | one chapter page, including its previous/next links |
| `story-chapters:{storyId}` | **every** chapter page of a story, and its chapter list. Only for a change that shows on all of them: story title, slug or visibility |
| `genre:{genreId}` · `tag:{tagId}` | listing pages |
| `home` · `rankings:{kind}` · `latest` · `announcement` | shared pages and blocks. `latest` is also on every **not-found** story and chapter page, so a publish replaces a 404 that was cached too early |

**A publish never revalidates `story-chapters`.** It changes at most three chapter pages: the new one and its two published neighbours. The handler names those by `chapter:{id}` (M0-18). For the same reason a chapter page must not carry `story:{storyId}`, which every publish revalidates (M0-16).

This replaces `story:<slug>` and `chapter:<storyId>:<n>` in FRONTEND-ARCHITECTURE §2–3.

Public URL scheme, built only by `catalog::api::public_paths`, mirrored by the Next.js routes:
- `/truyen/{slug}`
- `/truyen/{slug}/chuong-{n}`
- `/the-loai/{genreSlug}`
- `/tag/{tagSlug}`

### 8.4 Revalidation endpoint
- **Request:** `POST /api/revalidate` (Next.js, reachable only on the internal Docker network and refused by nginx from outside). Header `Authorization: Bearer ${REVALIDATE_SECRET}`; body `{ "tags": ["story:…", …] }`.
- **Responses:** `200 { "revalidated": n }`; `401` on a wrong secret; `422` on an unknown tag format.
- **Backend side:** the `PageRevalidator` port. After revalidating, the worker warms the changed pages (URLs built by `public_paths`) with a plain `GET` through the nginx refresh listener, which replaces the cached copy. A failed warm is retried (M0-18).

### 8.5 Screen → endpoint map
- **Where it lives:** every frontend spec lists, in "Interfaces you can use", the exact endpoints and the fields it renders.
- **M0 screens:**

| Screen | Server-side (ISR, no cookies) | Browser (after paint) |
|---|---|---|
| Home `/` | `GET /stories` | — |
| Story page `/truyen/{slug}` | `GET /stories/{slug}` | — |
| Chapter page `/truyen/{slug}/chuong-{n}` | `GET /stories/{slug}/chapters/{n}` | `POST /reads` (beacon) |

- **Release 1 screens:** the full map is written per screen as Phase 2 work, before the screen's spec, and uses API.md as the endpoint list.

## 9. Integration testing

| Level | What | Where |
|---|---|---|
| Architecture tests (CI) | crate graph equals §2; nothing `pub` outside `api`; each module's SQL touches only its own **PostgreSQL schema** (one schema per module: `catalog.stories`, `stats.read_dedupe`, …, checked from SQLx offline metadata); no module imports another's non-`api` path | `backend/tests/architecture.rs` |
| Facade contract tests | every facade function has tests in the **provider** crate: happy path, empty input, not found, permission. Consumers call the real provider against the real database (it is a monolith: no mocks); only ports are faked | `crates/modules/<m>/tests/api_*.rs` |
| Event contract tests | producer: serialization equals the golden file. Consumer: the golden file deserializes and the handler is idempotent (run twice gives the same result) | `backend/contracts/events/` + module tests |
| API contract | OpenAPI drift; every route against the access table (PL-02); generated TS client compiles | CI |
| Cross-side checks | error-code dictionary, cache-tag list, URL builder vs Next.js routes | CI |
| **Integration checkpoints** | end-to-end tests of one real flow through several modules, each its own module on the board (below), run on the local Compose stack | `e2e/` (Playwright + scripts) |

M0 integration checkpoints (added to `work/BOARD.md`):

| ID | Flow proven | Built from |
|---|---|---|
| IC-1 | seed → `GET` story and chapter through the API → shapes match OpenAPI | M0-08, M0-09, M0-11 |
| IC-2 | Next.js renders story and chapter pages from the API; second request served from ISR, not the API | IC-1, M0-15, M0-16 |
| IC-3 | `vocuc publish` → `chapter_published` event → revalidate → warm → page shows the new chapter through nginx; exactly one render | IC-2, M0-10, M0-17, M0-18, M0-21 |
| IC-4 | 1,000 beacons → flush within 60 s → counts in `read_dedupe` / `chapter_stats_daily` exact, duplicates removed | M0-12 |

Release 1 adds one checkpoint per main flow (ROADMAP §3.3 exit criteria 1). Examples: register → read → paragraph comment; publish → follower notified; report → staff hides → author informed → audit row.

## 10. Changing a contract

1. **A change to anything in §3, §5, §6 or §8 is a contract change.** It is proposed in its own small PR, labelled `contract`. The PR updates this document, the golden files or kernel types, and the specs of affected open modules. A coordinator or the owner approves it **before** implementation PRs depend on it.
2. **Additive changes** (new optional field, new function, new event) need only that approval.
3. **Breaking changes** follow expand → migrate → contract:
   1. add the new function or event version;
   2. move every caller or consumer (one module PR each);
   3. remove the old one.
4. **An executor agent that discovers its spec's contract is insufficient stops** with `BLOCKED: contract` (AGENTS.md §7). It never edits another module's facade.

## 11. How specs use this document

A module spec's "Interfaces you can use" copies the relevant rows of §5 and §6 (or of a finished provider's report), with exact signatures. Its "What to provide" copies the rows this module must implement. The agent therefore needs neither this whole document nor any finished code.
