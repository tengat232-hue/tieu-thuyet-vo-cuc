# 02 — Chief-engineer gap review of the whole design

- Status: DONE. Decisions proposed as ADR-036…043; items marked **OWNER** need the owner's choice.
- Agent: Claude Code (Opus 5.5)
- Date: 2026-12-19
- Method: every design document checked against what an executor agent needs in order to build, test, deploy and operate the system, and what the law requires before launch. Topics searched systematically across `docs/`, `work/` and `AGENTS.md`.

## 1. Summary

The core architecture is complete (modules, data, API, integration contracts, security, deployment, agent workflow). The review found **nine gaps**:
- one **legal gap with architectural impact** (G1);
- four gaps that would block or confuse agents in the very first modules (G2–G5);
- four gaps that must be closed before launch (G6–G9).

All have a proposed decision below. Two older items remain the owner's to decide: the email provider and the production domain.

| # | Gap | Severity | Decision |
|---|---|---|---|
| G1 | Decree 147/2024: phone-number authentication before users can post; possible social-network licence; minors | **launch blocker, legal** | ADR-036 |
| G2 | No local development environment or command contract, although the Definition of Done says "start the local stack" | blocks M0 | ADR-037 |
| G3 | Toolchain and runtime versions not pinned ("pin at the start of Phase 4", which is now) | blocks M0 | ADR-037 |
| G4 | No CI design: required checks, branch protection on `main`, dependency updates | blocks quality gates | ADR-038 |
| G5 | Release 1 work is not split into modules; only M0 is | planning | ADR-043 + board epics |
| G6 | Alerts have no destination; no incident runbook; no recovery-time target | before launch | ADR-039 |
| G7 | No browser/device support matrix; Zalo and Facebook in-app browsers ignored | before UI work | ADR-040 |
| G8 | SEO and link sharing undefined (metadata, Open Graph images, structured data) | before launch | ADR-041 |
| G9 | Product analytics undefined (risk of someone adding a third-party tracker) | before UI work | ADR-042 |

## 2. Gaps and proposed architecture

### G1 — Vietnamese law on social-network accounts (ADR-036)

**Finding.**
- SECURITY.md §8 says "no phone numbers". However, Decree 147/2024/ND-CP (in force since 25 Dec 2024) requires that **only accounts authenticated with a Vietnamese mobile number** may post or comment on social networks. Users without a Vietnamese number may use a personal identification number instead.
- Providers must keep basic user information (full name, date of birth, phone number) and provide it to authorities on request.
- Paragraph comments, ratings and author publishing make this platform a user-content service.
- The decree also regulates licensing of domestic social networks and accounts of children.
- Sources: [Government news portal](https://en.baochinhphu.vn/social-media-platforms-have-to-authenticate-users-via-phone-numbers-decree-111241112173317774.htm), [LuatVietnam](https://luatvietnam.vn/legal-updates/social-network-user-accounts-to-be-verified-with-subscriber-phone-numbers-892-100003-article.html), [KPMG summary](https://assets.kpmg.com/content/dam/kpmg/vn/pdf/Legal-Update/2025/02/decree-147-on-internet-services-en.pdf). A draft amendment is under discussion. **This is not legal advice: the owner must confirm the obligations with a Vietnamese lawyer before public launch.**

**Architecture (built so the legal answer changes only configuration):**
- **Reading stays open:** guests and new accounts can read everything, with no phone needed.
- **Posting capabilities** (`comment.create`, `rating.create`, `report.create`, `author.profile.create`, chapter publish) require `phone_verified` when the setting `identity.posting_requires_phone` is on (production default **on**, test site off).
- **Phone verification** lives in `identity`:
  - Vietnamese mobile numbers in E.164 (`+84…`), one-time code by SMS through a new port **`SmsSender`** (adapters: a Vietnamese SMS/OTP provider; a log-only adapter for local and test);
  - codes are 6 digits, valid 5 min, hashed, at most 5 attempts;
  - **anti-SMS-pumping limits:** 3 codes per number per hour, 5 per account per day, 20 per IP prefix per day, Turnstile before sending, Vietnamese prefixes only;
  - one number may verify at most 1 active account.
- **Fallback for users without a Vietnamese number:** an ID-number path is reserved behind a flag (Release 2), only if counsel says it is needed.
- **Data:**
  - `identity.phone_numbers` (`user_id`, `e164` encrypted at rest with the app key, `e164_hash` for uniqueness, `verified_at`);
  - optional `full_name` and `birth_date` columns in `identity.users`, collected only if counsel confirms they are required;
  - all of it is personal data under Decree 13 (consent text, purpose, retention until account deletion, export on request).
- **Minors:** registration asks for the year of birth. Under-16 handling (guardian consent) is a setting-driven flow, defined after legal confirmation; until then the terms require age ≥ 16.
- **Licence:** whether a social-network licence (or a lighter registration) is needed is a **launch gate**, added to ROADMAP §3.3.

**OWNER:**
1. consult a lawyer (licence, phone verification, minors, data to keep);
2. pick an SMS OTP provider (needs a Vietnamese brandname registration; cost is a few hundred VND per OTP).

### G2 + G3 — Developer environment, command contract, pinned versions (ADR-037)

**Finding.** AGENTS.md §5 requires "start the local stack" and "the whole repository's test command", but neither exists in the design. Versions were deferred to Phase 4, and M0 is Phase 4's start.

**Architecture:**
- **One task runner, `just`.** A `justfile` at the root is the **command contract**; every agent and CI job uses the same recipes:

| Recipe | Does |
|---|---|
| `just setup` | install toolchains via pinned files, `pnpm install`, `cargo fetch` |
| `just up` / `just down` | local stack with `compose.dev.yml`: PostgreSQL, api, worker, next (+ Mailpit for mail, log SMS adapter) |
| `just db-reset` | drop, migrate, seed small dev data |
| `just test` | **whole repository**: backend unit + integration (test databases from a migrated template), frontend unit/component |
| `just check` | fmt, clippy `-D warnings`, ESLint, `tsc`, `cargo deny`, `pnpm audit`, OpenAPI/TS/error-code/cache-tag drift, architecture test |
| `just e2e` | Playwright + integration checkpoints against `just up` |
| `just seed-test-data` | the M0 500 × 100 dataset |

- **Rules:**
  - A module that adds a component extends the recipes in the same PR.
  - `just test` and `just check` always cover the whole repository.
  - CI calls exactly these recipes, so "it passed locally" means the same thing as in CI.
- **Pinned versions** (exact patch versions are written in the files by the first module that needs them):
  - Rust stable in `rust-toolchain.toml`;
  - Node.js active LTS in `.node-version`;
  - pnpm via `packageManager` in `package.json`;
  - **PostgreSQL 18** in every Compose file and in CI. PostgreSQL 18 has native `uuidv7()`, which matches ADR-010 (UUIDv7 IDs).
  - Versions are upgraded deliberately, one PR each, never implicitly.
- **Board change:** new module **M0-25** "local dev stack + justfile", placed right after M0-01; M0-04 onward depend on it.

### G4 — CI and repository governance (ADR-038)

**Architecture:**
- **Workflows:**
  - `ci.yml` runs on every PR. Jobs: `check`, `test-backend` (PostgreSQL 18 service), `test-frontend`, `e2e` (when frontend or API files change), `build-images` (arm64, no push on PRs).
  - `release.yml` runs on merge to `main`: build and push images to GHCR tagged with the SHA.
  - `deps.yml`: weekly Dependabot (or Renovate) grouped updates for Cargo, npm, GitHub Actions and Docker base images; they merge only through the normal gates.
- **Branch protection on `main`** (GitHub setting, **OWNER approval**): PR required; required checks `check`, `test-backend`, `test-frontend`, `build-images`; branch must be up to date; no force-push or deletion; linear history optional.
  - The protection is enabled when M0-02 adds the first CI job. Until then the required-check names don't exist.
- **PR hygiene:** labels `module`, `spec`, `contract`, `docs`, `ops`; a PR template that contains the Definition-of-Done checklist; squash or merge commits allowed (the owner decides; the current practice is merge commits).
- **Time budget:** CI under 15 min per PR (caching with `Swatinem/rust-cache`, pnpm store, sqlx offline mode).

### G5 — Release 1 module breakdown (ADR-043)

**Finding.** Only M0 is split. As chief engineer, the coordinator role belongs to Claude; Release 1 must also be decomposed.

**Decision.**
- Release 1 is organised in **epics**, listed now on the board with ID prefixes and dependencies.
- Each epic is split into micro-modules and specs **just in time**, when M0 has passed IC-3. Splitting earlier would bake in assumptions that the walking skeleton may change.
- The split order follows the dependency graph (INTEGRATION §2).

| Epic | ID prefix | Depends on | Content |
|---|---|---|---|
| E1 Kernel and platform completion | `PL-` | M0 | sessions store, rate-limit store, cache, counters, events fan-out, ports and adapters |
| E2 Governance | `GV-` | E1 | audit, settings, flags, announcement |
| E3 Identity | `ID-` | E2 | register/login/logout, email verify, reset, sessions, CSRF, roles and bundles, 2FA, sanctions, deletion (phone verification deferred, ADR-036) |
| E4 Media | `MD-` | E3 | upload, processing, variants, OG image variant |
| E5 Catalog | `CT-` | E3, E4 | genres, tags, author profile, Studio story/chapter CRUD, autosave, publish, milestones, search, listings |
| E6 Library | `LB-` | E5 | shelf, progress sync, read markers, bookmarks, guest merge |
| E7 Community | `CM-` | E5 | comments (paragraph), replies, author replies, ratings, follows |
| E8 Stats | `ST-` | E6, E7 | counters, daily stats, heat, presence, Studio stats |
| E9 Discovery | `DS-` | E8 | rankings with movement, search endpoints, suggestions, related stories |
| E10 Notify | `NT-` | E7 | new-chapter fan-out, notification list and prefs, email verification/reset mails |
| E11 Moderation | `MO-` | E7 | reports, queue, decisions, pre-review policy, takedown |
| E12 Console | `CO-` | E8, E11 | control-room endpoints |
| E13 Frontend foundation | `FE-` | M0 | production tokens (Noto Serif Display + corrected palette), layout shells, navigation (bottom/top), API client, error dictionary, motion primitives (ADR-029) |
| E14 Screens | `UI-` | E13 + their backend epics | each approved prototype screen split into components and sub-pages |
| E15 Operations | `OP-` | M0 | production Compose, Cloudflare, backups to R2 + restore drill, alerts, runbook, deploy script |
| E16 Integration and launch | `IC-`, `LT-` | all | flow checkpoints, load tests, security review, legal gates |

### G6 — Alerts, runbook, recovery targets (ADR-039)

**Architecture:**
- **Alert channel:** a Telegram bot (free, instant on the owner's phone, simple HTTPS call) through a new port `Alerter`, with email as a second adapter.
  - Sources: the host checks of DEPLOYMENT §9, the uptime monitor, application alerts (error rate > 2% for 5 min, p95 > 1.5 s for 10 min, job queue dead letters > 0, backup job failed, certificate < 14 days, disk > 80%).
  - Throttled: one message per alert kind per 30 min.
- **`docs/RUNBOOK.md`** (written in E15): restart a service, roll back a release, restore from backup, disk full, memory pressure on the shared host, certificate renewal failure, Cloudflare "under attack" mode, rotate a leaked secret, rebuild the VPS from the repository plus backups.
- **Targets:** RPO ≤ 1 h (already in DEPLOYMENT §11); **RTO ≤ 4 h** for a full VPS rebuild, ≤ 15 min for a bad release (image rollback). Checked by the pre-launch restore drill.

**OWNER:** confirm Telegram as the alert channel.

### G7 — Browser and device support (ADR-040)

- **Supported:**
  - iOS Safari 16+;
  - Chrome for Android, the last 2 major versions, including low-end phones (4 GB RAM);
  - desktop Chrome, Edge, Firefox and Safari, last 2 versions;
  - **Zalo and Facebook in-app browsers.** Most Vietnamese readers arrive from links shared in Zalo and Facebook, so these must work.
- **Test profiles in Playwright:** iPhone 13 (WebKit), Pixel 7 (Chromium) with 4× CPU throttling and Fast 3G, laptop 1440 px.
  - Motion checks (ADR-029) run on the throttled Android profile.
  - In-app browsers are checked manually on real phones at each screen approval.
- **Baseline:** no API beyond the baseline without a fallback (e.g. View Transitions only as enhancement); the reader works without JavaScript for text (ISR HTML).
- **Accessibility target:** WCAG 2.2 AA.

### G8 — SEO and link sharing (ADR-041)

- **Every public page has:**
  - title and description from content, **canonical URL** (production domain from config);
  - `hreflang="vi"`;
  - Open Graph and Twitter card;
  - **JSON-LD** `Book` on story pages, `Chapter` (`isPartOf` the book) on chapter pages, `BreadcrumbList` everywhere.
- **Open Graph image:** a 1200×630 variant produced by `media.process` from the cover at upload time (no runtime image generation on the 1-core Next.js budget), plus a static fallback image.
- **Sitemaps** (FRONTEND-ARCHITECTURE §2), `robots.txt` per environment (test site disallows everything).
- **Slug changes** answer 301 redirects from `story_slug_history`.
- **SEO checks** in E14 module specs: one Playwright assertion per page type for canonical, OG and JSON-LD validity.

### G9 — Product analytics (ADR-042)

- **No third-party trackers or ad scripts** in v1 (no Google Analytics or Facebook pixel). Reasons: CSP, Decree 13 consent burden, page weight, and reader trust.
- **Product numbers come from first-party data that already exists:** reads, follows, comments, rankings and presence (stats module), shown in the control room.
- **Funnels** (visit → register → first comment; author → first publish) are computed nightly from domain tables into `stats` aggregates. Release 2 adds a funnel panel.
- **Optional:** Cloudflare Web Analytics (cookie-less) on production for traffic sources. It needs no code beyond a CSP allowance; owner choice.

## 3. Checked and found complete (no action)

- **Areas:** the module boundaries and dependency graph; facades, events and transactions; the data model and indexes; the API catalogue; the security controls; sessions and 2FA; caching and capacity; Redis-ready rules; deployment on the shared host; staging vs production on one machine (DEPLOYMENT §13.4); backups (pending the R2 account); zero-downtime deploy and rollback; the agent workflow.
- **Data migration from v1:** none planned. If the old site holds real data worth keeping, the owner should say so; an import module would then be added to E15.

## 4. Owner decisions

**Answered 2026-12-19:** G1 — Decree 147 deferred until the project becomes a company (ADR-036 kept as the plan, nothing built in Release 1); G6 — Telegram accepted; v1 data — ignored, no migration. Still open: branch protection (at M0-02), Cloudflare Web Analytics, production domain, email provider, R2 account, monetization timing.

Original questions:

1. **G1:** lawyer consultation (licence, phone verification, minors, data to keep) before launch, and the choice of SMS OTP provider.
2. **G4:** approve branch protection on `main` when the first CI job exists.
3. **G6:** Telegram as the alert channel.
4. **G9:** optional Cloudflare Web Analytics on production.
5. **v1 data:** does the old system hold data that must be migrated?
6. Still open from before: production domain, email provider, R2 account, monetization timing.
