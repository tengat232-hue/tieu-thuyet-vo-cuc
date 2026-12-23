# Requirements — Tiểu Thuyết Vô Cực

Owner-written product requirements, 2026-12-19. This document states **what**
the product must do and the constraints it must respect. **How** it is built —
architecture, module split, implementation order — is for Claude to decide
and record in the architecture/roadmap docs, within these requirements and
the approved design direction (`docs/DESIGN-DIRECTION.md`).

Language rule: code, comments, commits, reports and this document in English;
website UI and content in Vietnamese.

## 1. Product

A Vietnamese novel/comic reading and publishing platform. Readers read for
free; authors publish and grow an audience; staff moderate; admin runs the
platform from a decision dashboard.

- Brand: gold / white / sea-blue. Approved design direction: prototype P
  "Vòng Vô Cực" (Infinity Orbit) and its approved screen set in
  `prototypes/` — each screen carries one original idea (story thread,
  infinity-thread reader, genre constellation, living bookshelf, living
  writing desk, control room). Production UI must preserve these ideas and
  their motion quality; no imitation of other platforms' layouts.
- Responsive, mobile-first: phone (bottom navigation) and laptop (top
  navigation) are both first-class.
- Vietnamese text must render correctly everywhere (full diacritics,
  Vietnamese-subset fonts, self-hosted).

## 2. Roles and permissions

Four roles, capability-based permissions (not hard-coded role checks):

1. **Reader** — read, follow stories/authors, bookshelf, paragraph comments,
   ratings, reading progress sync across devices.
2. **Author** — everything a reader can do, plus Author Studio: create/edit
   stories and chapters, free-form tags, cover upload, statistics.
3. **Staff** — limited capability bundles granted by admin (e.g. moderation
   queue only). Every staff action is audit-logged.
4. **Admin** — full control: user/role management, capability grants,
   moderation, platform settings, decision dashboard.

Staff and admin accounts require two-factor authentication.

## 3. Reader features

- **Home**: Infinity Orbit hero with featured stories; trending list;
  weekly ranking; latest chapter updates; genre entry points.
- **Genre browse**: constellation map (star size = story count), click to
  filter; two-level genre taxonomy plus free-form author tags; sort by
  reads / rating / latest update.
- **Story detail**: cover, synopsis, author, stats (reads, rating,
  followers, chapters), tags, follow button, read-from-start and
  continue-reading, chapter list, "Mạch truyện" story thread with plot
  milestones and the reader's progress, related stories.
- **Reader**: chapter text with drop cap; font-size control; Giấy / Vàng /
  Đêm themes; infinity-thread progress rail; paragraph-level comments
  (comment on a specific paragraph, counts shown inline); bookmark;
  previous/next chapter; progress saved automatically and synced.
- **Bookshelf**: only the 5 most recently read books on the living shelf
  (spines fill gold by progress, hover pulls a book out); the full library
  below as a searchable, sortable grid (recent / nearly finished / title).
  Must stay fast and usable with 100+ books.
- **Rankings**: weekly/monthly/all-time by reads, with per-story movement.
- **Search**: stories and authors, Vietnamese diacritic-insensitive
  (searching "vo cuc" finds "Vô Cực").
- **Account**: register/login, profile, reading history, followed
  stories/authors with new-chapter notifications.

## 4. Author features (Studio)

- Create/edit story: title, synopsis, two-level genre, free-form tags,
  cover image upload.
- Write/edit chapters in a focused editor: live word count against a goal,
  autosave drafts, publish in one action; scheduled publishing is a plus.
- Statistics: reads today with trend, new followers, comments, per-chapter
  reader heat (which chapters get re-read most).
- New comments on own stories, reply as author.
- Publishing a chapter notifies followers.

## 5. Staff and admin features

- **Moderation queue**: new stories/chapters and reported content, approve /
  reject in place; rejected content returns to the author with a reason.
- **Admin dashboard** ("Phòng điều hành"): readers online, reads today, new
  chapters today, pending moderation count; 24-hour reads chart; live
  activity feed; decisions possible from this one screen.
- User management: search users, grant/revoke staff capability bundles,
  suspend accounts.
- Platform settings: feature flags (see §7), announcement banner.
- Audit log of every staff/admin action, viewable by admin.

## 6. Content and data

- Stories have chapters; chapters have stable identity so paragraph
  comments survive chapter edits.
- Rankings and read counts must be correct under concurrent reading
  (1,000 concurrent users target, see §8).
- Covers are real uploaded images; the platform generates the sizes it
  needs. (Prototype SVG covers are placeholders only.)
- Content takedown path for copyright complaints; privacy policy and
  Vietnamese data-protection compliance (Decree 13/2023) before public
  launch.

## 7. Monetization

Completely free at launch. No coins, no VIP, no paywall in v1. The design
must not paint us into a corner: monetization (coins/VIP/ads) can be added
later behind a feature flag without rebuilding the reading flow.

## 8. Infrastructure constraints (facts, not choices)

- Runs on the owner's Oracle VPS (ARM): shared machine, 3 cores / 16 GB RAM
  / 136 GB disk total, project budget ≈ 2.7 cores / 6 GB RAM; host nginx
  1.20 already serves 4 other domains on 80/443 with certbot; SELinux
  enforcing. Do not replace the host nginx.
- Target: 1,000 concurrent users reading comfortably.
- Current address: `thuvienvocuc.duckdns.org` (production server; tests run elsewhere, DEPLOYMENT §13). A real domain is still needed for
  CDN (DuckDNS cannot join Cloudflare) — owner decision pending.
- 100% environment-based config: no hard-coded domains, IPs, or keys;
  `.env.example` is living documentation.
- Backups with a tested restore drill before launch.

## 9. Quality bar

- Frontend polish is a product feature, not decoration: motion must be
  smooth (no hover flicker, no jank), original, and tied to real actions.
  The owner reviews each screen against the anti-imitation rule.
- Every module ships with tests and a pass/fail report (see
  `docs/WORKFLOW.md`); approval gates before production code.
- Security: anti-scraping rate limits that stay generous for shared-IP
  (CGNAT) Vietnamese users, upload validation, CSRF protection, secure
  sessions.

## 10. For Claude to decide

Architecture, tech-stack confirmation, module split, build order, and the
M0 walking-skeleton scope are Claude's to finalize in the architecture and
roadmap docs, respecting §§1–9 and the existing ADRs. Where a requirement
above conflicts with an existing ADR, flag it explicitly instead of silently
choosing. Open owner decisions: real domain for CDN; monetization timing
(after launch).
