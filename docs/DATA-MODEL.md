# Data Model

Status: DRAFT for owner approval. PostgreSQL schema for v2 (ADR-005: PostgreSQL is the only data store). Column lists show the important fields; exact types and constraints are finalized in each module's migration. Owners per table follow DOMAIN.md §1 — **only the owning module reads or writes a table**.

Conventions:
- Primary keys `uuid` v7 (`id`), except lookup tables (`smallint`) and append-heavy tables (`bigint` identity).
- Timestamps `timestamptz` UTC; `created_at` and `updated_at` on mutable tables.
- Soft delete with `deleted_at`; purged after 30 days by `purge.soft_deleted`.
- Enums as PostgreSQL `enum` types owned by the module (added values only, never renamed).
- Case-insensitive text (`citext`) for emails, handles, slugs.
- Extensions: `citext`, `unaccent`, `pg_trgm`.
- Every foreign key used in a filter has an index; listed indexes are the hot paths.

## 1. identity

| Table | Key columns | Notes / indexes |
|---|---|---|
| `users` | `id`, `handle` citext unique, `email` citext unique null, `email_verified_at`, `display_name`, `avatar_media_id`, `bio`, `status` (unverified, active, suspended, banned, deleted), `suspended_until`, `totp_secret_enc` null, `totp_enabled_at`, `mfa_last_step` bigint null (last accepted step of a code, 0025), `terms_accepted_at` null, `terms_version` null (consent at registration, 0026), `created_at`, `updated_at`, `deleted_at` | `users_handle_prefix_idx` on `(lower(handle::text) text_pattern_ops)` (search by the start of a handle, 0025); partial idx `users_deletion_due_idx (deleted_at) where deleted_at is not null and email is not null` (0026) |
| `credentials` | `user_id` pk, `password_hash` (Argon2id PHC string), `password_changed_at` | separate table so user reads never load hashes |
| `sessions` | `id`, `user_id`, `token_hash` bytea unique, `created_at`, `last_seen_at`, `idle_expires_at`, `absolute_expires_at`, `ip_prefix` (/24 or /48), `user_agent` (truncated), `mfa_at` (last accepted 2FA or recovery code; never a password, #300) | idx `user_id`; cleanup job deletes expired |
| `email_tokens` | `token_hash` pk, `user_id`, `purpose` (verify_email, reset_password), `expires_at`, `used_at` | single use, 30 min (reset) / 48 h (verify) |
| `sent_mails` | `id` bigint identity, `user_id`, `purpose`, `sent_at` | the mail budget, never an address (0026); idx `(user_id, purpose, sent_at)`, idx `(sent_at)`; deleted after 24 hours |
| `recovery_codes` | `user_id`, `code_hash` (SHA-256), `used_at` | pk (`user_id`, `code_hash`); 10 for each second factor, single use (0025) |
| `roles` | `id` smallint, `key` unique, `name`, `is_system` | seeded: reader, author, staff, admin (ADR-030) + capability bundles `staff-moderation`, `staff-support` (`is_system = false`, editable) |
| `role_capabilities` | `role_id`, `capability` text | pk both |
| `user_roles` | `user_id`, `role_id`, `granted_by`, `granted_at` | pk both |

**Deferred (ADR-036), not created in Release 1:** `identity.phone_numbers`: `user_id` pk, `e164_encrypted`, `e164_hash` unique (one active account per number), `verified_at`; `identity.phone_codes`: `user_id`, `code_hash`, `expires_at`, `attempts` (ADR-036). Optional `users.full_name`, `users.birth_year` — added only if legal counsel requires them.

`users.is_owner` bool (at most one true, partial unique index; set only by CLI or `owner.transfer`).

## 2. catalog

| Table | Key columns | Notes / indexes |
|---|---|---|
| `author_profiles` | `user_id` pk, `pen_name`, `name_key` unique (CN-01, #305), `bio`, `follower_count`, `trusted_at` null, `created_at` | `trusted_at` set when first story is approved |
| `genres` | `id` smallint, `parent_id` null, `slug` unique, `name`, `sort_order` | fixed tree, seeded |
| `tags` | `id` uuid, `slug` citext unique, `name`, `story_count` | |
| `stories` | `id`, `slug` citext unique, `author_id`, `title`, `synopsis`, `cover_media_id`, `review_state` (draft, pending_review, approved, rejected, hidden, deleted), `progress` (ongoing, completed, hiatus), `format` (novel default; manga, comic, webtoon — MEDIA §2), `reading_direction` (null, rtl, ltr, vertical), `published_chapter_count`, `word_count`, `first_published_at`, `last_chapter_at`, `title_norm` text and `search_doc` tsvector (written by catalog from the Rust `normalize_vi` of title A, pen name B, tags C, synopsis D; not a generated column, ALGORITHMS §7), `created_at`, `updated_at`, `deleted_at` | partial idx `(last_chapter_at desc) where visible`; GIN `search_doc`; GIN `gin_trgm_ops` on `title_norm`; B-tree `text_pattern_ops` on `title_norm`; idx `author_id` |
| `story_slug_history` | `slug` pk, `story_id` | old slugs → 301 redirect |
| `story_genres` | `story_id`, `genre_id` | pk both; idx `genre_id` |
| `story_tags` | `story_id`, `tag_id` | pk both; idx `tag_id` |
| `volumes` | `id`, `story_id`, `number`, `title` | unique `(story_id, number)` |
| `chapters` | `id`, `story_id`, `volume_id` null, `number` int null (set at first publish), `draft_order`, `title`, `state` (draft, scheduled, published, hidden, deleted), `scheduled_at`, `published_at`, `current_revision_id`, `word_count`, `created_at`, `updated_at` | unique `(story_id, number)`; partial idx `(story_id, number) where state = 'published'`; partial idx `(scheduled_at) where state = 'scheduled'` |
| `chapter_revisions` | `id`, `chapter_id`, `revision_no`, `content` jsonb `COMPRESSION lz4` (block document, ADR-008; ALGORITHMS §4), `author_note`, `word_count`, `created_by`, `created_at` | immutable; unique `(chapter_id, revision_no)` |

Visible story = `review_state = 'approved' and published_chapter_count > 0 and deleted_at is null`.

`story_milestones`: `story_id`, `chapter_id`, `title` (≤ 60), `position` — pk `(story_id, chapter_id)`; ≤ 50 per story; drives the "Mạch truyện" thread.

## 3. library

| Table | Key columns | Notes |
|---|---|---|
| `library_entries` | `user_id`, `story_id`, `in_reading` bool, `is_favorite` bool, `added_at`, `last_read_at` | pk both; idx `(user_id, last_read_at desc)` |
| `reading_progress` | `user_id`, `story_id`, `chapter_number`, `paragraph_id`, `updated_at` | pk both; history view = this table ordered by `updated_at` |
| `story_reads` | `user_id`, `story_id`, `read_bitmap` bytea | pk both; bit *n* = chapter *n* read (read markers, "đã đọc"), compact for long stories |
| `bookmarks` | `id`, `user_id`, `chapter_id`, `paragraph_id` null, `note` null (≤ 200), `created_at` | idx `(user_id, created_at desc)`; ≤ 500 per reader |

Bookshelf with 100+ books: `GET /me/library` searches and sorts in SQL (title trigram, `last_read_at`, progress ratio) with cursor pagination; the living shelf reads the 5 newest rows of the same index.

## 4. community

| Table | Key columns | Notes / indexes |
|---|---|---|
| `comments` | `id`, `story_id`, `chapter_id` null, `paragraph_id` null, `parent_id` null, `user_id`, `body`, `is_spoiler`, `state` (visible, hidden, deleted), `like_count`, `reply_count`, `created_at`, `edited_at` | idx `(chapter_id, paragraph_id, created_at)`; idx `(story_id, created_at) where chapter_id is null`; idx `(parent_id, created_at)`; idx `(user_id, created_at)` |
| `comment_likes` | `comment_id`, `user_id`, `created_at` | pk both |
| `ratings` | `story_id`, `user_id`, `score` 1–5, `review` null, `created_at`, `updated_at` | pk both; idx `(story_id, updated_at desc) where review is not null` |
| `story_follows` | `user_id`, `story_id`, `created_at` | pk both; idx `story_id` (notification fan-out) |
| `author_follows` | `user_id`, `author_id`, `created_at` | pk both; idx `author_id`; fan-out unions story and author followers, de-duplicated |

`comments.is_author_reply` bool (set when the commenter owns the story; shown as a badge).

## 5. stats

| Table | Key columns | Notes |
|---|---|---|
| `read_dedupe` | `day` date, `viewer_key` bytea (hash of user id, or device cookie + IP prefix), `chapter_id` | pk all three; **partitioned by day**, partitions older than 2 days dropped |
| `story_stats_daily` | `story_id`, `day`, `reads`, `new_follows`, `new_comments`, `new_ratings` | pk `(story_id, day)`; Studio charts, ranking input |
| `chapter_stats_daily` | `chapter_id`, `day`, `reads`, `rereads` | pk; retention chart and reader heat (`rereads` = logged-in readers whose read bitmap already had the chapter on an earlier day) |

`stats.vote_sums` (CM-02; pk `(target_type, target_id)`, `target_type` story or author): `followers`, `comments`, `rating_count`, `rating_sum`, `rating_sq_sum` as bigint, the plain sums of all handled community events. A sum may be below 0 while an event is still on its way; the counters of catalog get only the change of max(0, sum), so the order of the events does not matter.

Readers online: in-process `CounterStore` (ADR-032), not stored; `readers_online` sampled every 5 min into `stats.metrics_samples` (`at`, `key`, `value`, retention 30 days) for the 24-hour chart.

Denormalized counters in the narrow table `catalog.story_counters` (`story_id` pk, fillfactor 80, so batched updates are HOT updates — ALGORITHMS §4; it also holds `rating_sq_sum` and the decayed hot sums `hot_l_reads`, `hot_l_follows`, `hot_l_comments`, `hot_l_ratings`, `hot_l_chapters` as f64, `-Infinity` when empty — ALGORITHMS-MATH §3, §4; owned by catalog; stats and community change them only through `catalog::api::apply_counter_deltas`, in batches — INTEGRATION §5.3; never by readers' requests): `total_reads`, `follower_count`, `rating_avg`, `rating_count`, `comment_count`.

## 6. discovery

| Table | Key columns | Notes |
|---|---|---|
| `ranking_snapshots` | `kind` (hot, weekly, monthly, all_time, top_rated, new), `rank`, `story_id`, `score`, `previous_rank` null, `computed_at` | pk `(kind, rank)`; replaced atomically per kind (hot every 10 min, others hourly); `previous_rank` gives movement ▲▼ against the previous snapshot of the same kind |
| `story_recommendations` | `story_id`, `rank`, `recommended_story_id`, `score` | pk `(story_id, rank)`; nightly from co-reading |

Search uses `stories.search` (no extra table); the query runs inside catalog (`catalog::api::search`), discovery calls it (INTEGRATION §5.3).

## 7. moderation

| Table | Key columns | Notes |
|---|---|---|
| `moderation_cases` | `id`, `kind` (story_review, content_report, user_report, copyright), `target_type` (story, chapter, comment, user), `target_id`, `state` (open, in_review, resolved, dismissed), `sla_minutes`, `due_at`, `report_count`, `assigned_to`, `locked_until`, `decision`, `decision_reason`, `decided_by`, `decided_at`, `created_at` | unique `(target_type, target_id) where state in (open, in_review)`; idx `(due_at, id)` over the same rows |
| `reports` | `id`, `case_id`, `reporter_id`, `reason` (spam, harassment, hate, violence, sexual, minors, copyright, other), `details`, `created_at` | unique `(case_id, reporter_id)` — one report per person per case |
| `takedown_requests` | `id`, `claimant_name`, `claimant_email`, `work_title`, `urls` text[], `statement`, `case_id`, `created_at` | public copyright form (Captcha, rate-limited); contact data deleted 2 years after the case closes |
| `sanctions` | `id`, `user_id`, `kind` (suspend, ban, comment_mute), `reason`, `starts_at`, `ends_at` null, `created_by`, `revoked_at`, `revoked_by` | idx `(user_id) where revoked_at is null` |

## 8. governance

| Table | Key columns | Notes |
|---|---|---|
| `audit_log` | `id` bigint identity, `at`, `actor_id`, `actor_capabilities` (snapshot), `action`, `target_type`, `target_id`, `before` jsonb, `after` jsonb, `reason`, `request_id`, `ip_prefix` | **append-only**: the application role has INSERT/SELECT only; idx `(at desc)`, `(actor_id, at desc)`, `(target_type, target_id)` |
| `settings` | `key` pk, `value` jsonb, `updated_by`, `updated_at` | limits (DOMAIN §5), ranking weights |
| `feature_flags` | `key` pk, `enabled`, `description`, `updated_by`, `updated_at` | registration, comments, uploads, ai_moderation, monetization |
| `announcements` | `id`, `text` (≤ 200), `link` null, `starts_at`, `ends_at`, `created_by` | at most one active; served cached |

`settings` gains `moderation.prereview` (`untrusted` \| `all` \| `none`, ADR-031).

## 9. notify

| Table | Key columns | Notes |
|---|---|---|
| `notifications` | `id`, `user_id`, `kind` (new_chapter, reply, comment_liked, moderation_result, system), `payload` jsonb, `group_key` (for batching "Lan và 12 người khác"), `read_at`, `created_at` | idx `(user_id, created_at desc)`; partial idx unread; deleted after 90 days |
| `notification_prefs` | `user_id` pk, `new_chapter_inapp`, `new_chapter_email_digest`, `replies`, `likes` | |

## 10. media

| Table | Key columns | Notes |
|---|---|---|
| `media` | `id`, `owner_id`, `purpose` (cover, avatar, banner, illustration, page, strip, import), `state` (uploading, uploaded, processing, ready, failed), `sha256` bytea, `original_key`, `variants` jsonb (width → key + bytes), `bytes`, `width`, `height`, `dominant_rgb` bytea(3), `dhash` bigint null, `created_at` | content-addressed keys `orig/{sha256}`, `v/{sha256}/…` (MEDIA §7); originals kept in private storage; mark-and-sweep GC of unreferenced objects older than 7 days |
| `media_refs` | `media_id`, `owner_kind`, `owner_id` | pk all three; reference count for GC and dedupe |

## 11. platform

| Table | Key columns | Notes |
|---|---|---|
| `jobs` | `id` bigint identity, `kind`, `payload` jsonb, `dedupe_key` null, `run_at`, `attempts` (grows at claim; also the fencing token), `max_attempts`, `lost_runs`, `locked_by`, `locked_until`, `last_error`, `created_at`, `finished_at` | partial idx `(run_at) where finished_at is null`; unique `dedupe_key where finished_at is null`; finished jobs deleted after 7 days |
| `schedule_slots` | `schedule` text PK, `last_slot` bigint, `updated_at` | one row per schedule; a slot is taken in the transaction that enqueues its job (M0-05a) |
| `idempotency_keys` | `key`, `user_id`, `request_hash`, `response_status`, `response_body`, `created_at` | pk `(user_id, key)`; 24 h retention |

## 12. Database roles and migrations

- Schemas: **one PostgreSQL schema per module** (`identity`, `catalog`, `library`, `community`, `stats`, `discovery`, `moderation`, `governance`, `notify`, `media`, `platform`); tables in this document live in their module's schema (e.g. `catalog.stories`). CI checks that each module's SQL references only its own schema (INTEGRATION §9).
- Roles: `vocuc_migrator` (owns schema, used only by `vocuc migrate`), `vocuc_app` (DML on module tables, INSERT/SELECT only on `audit_log`), `vocuc_readonly` (backups verification, ad-hoc analysis). The rights come from default privileges set by the role script before the first migration (M0-20), so migrations never grant table rights. `vocuc_app` may only read `public._sqlx_migrations`: the role script creates that table itself (M0-20). Work that needs DDL at run time (read partitions) goes through a `security definer` function (M0-12a).
- **Append-only tables:** the default privileges also give `vocuc_app` UPDATE and DELETE on every new table. So the migration that creates a table marked **append-only** in this document revokes them in the same file, when the role exists, as `0001` does for its grants: `revoke update, delete on governance.audit_log from vocuc_app`. The module's pack has a test that connects as `vocuc_app`: INSERT and SELECT work, UPDATE, DELETE and TRUNCATE fail with `permission denied`.
- Migrations: one ordered SQLx migrations directory, file names prefixed by module (`0007_catalog_chapters.sql`). Every migration is **backward compatible** with the previous release (expand → deploy → contract), run as a separate step before deploying (DEPLOYMENT.md §6).
- **Migrations run while the site serves (M0-04a).** `vocuc migrate` waits at most 200 ms for a lock, then rolls the migration back and tries it again, for up to 60 s. So a migration:
  - takes all its table locks first, in one statement at the top (`lock table … in access exclusive mode`);
  - does slow work (backfills, scans) outside, in a migration that holds no strong lock;
  - never holds a strong lock for more than 0.5 s. After about 0.8 s a waiting reader could be the one that PostgreSQL ends;
  - is never marked `-- no-transaction`: the run refuses it. `create index concurrently` on a big table needs that mark, so it needs a change spec first.
- Seeds: genres (29 Vietnamese genres, may reuse v1 seed data), system roles and capabilities, default settings and flags. Test data seeding is a separate command, never run in production.

## 13. Size estimate (why one PostgreSQL is enough)

| Data | Estimate at 10,000 stories / 1M chapters |
|---|---|
| Chapter revisions (≈ 3,000 words, ≈ 18 KB JSON each, TOAST-compressed) | ≈ 10–20 GB including old revisions |
| Comments (5M × ≈ 300 B) | ≈ 2 GB with indexes |
| Everything else | < 2 GB |

Fits the disk budget (DEPLOYMENT.md §1) with room for backups to leave the machine. Revision pruning (keep the last 20 per chapter) is available if needed.
