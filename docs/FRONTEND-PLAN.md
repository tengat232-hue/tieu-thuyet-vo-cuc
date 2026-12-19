# Frontend Design Plan — Tiểu Thuyết Vô Cực v2

Status: DESIGN ONLY. No code until owner approves this plan + Figma screens.
Inputs: Figma homepage (laptop+phone, approved direction), downloaded frontend skills, architecture doc.

> **Update 2026-12-19:** the visual direction is now the owner-approved Infinity Orbit screen set — see [DESIGN-DIRECTION.md](DESIGN-DIRECTION.md) and ADR-028/029. Figma is replaced by coded prototypes in `prototypes/`. Structure, components, reader behaviour and copy in this plan still apply; palette, fonts and the homepage hero described below are superseded.

**Detailed design specs** (this plan is the overview; details live in `docs/frontend/`):
- [01-TOKENS.md](frontend/01-TOKENS.md) — colors with contrast checks, reader themes, type scale, spacing, grid, radius, shadow, motion
- [02-COMPONENTS.md](frontend/02-COMPONENTS.md) — anatomy, variants, states and accessibility of every component
- [03-SCREENS.md](frontend/03-SCREENS.md) — routes, render modes and wireframes for every screen (reader, studio, staff, admin)
- [04-READER.md](frontend/04-READER.md) — chapter reader: navigation, settings, progress, paragraph comments, performance
- [05-COPY-AND-STATES.md](frontend/05-COPY-AND-STATES.md) — Vietnamese voice, number/date formats, UI dictionary, empty/error states, accessibility checklist

## 1. Design language

- **Identity:** gold / white / sea-blue. White base, sea-blue `#0E7C86`/`#0B5A68` for navigation + actions, gold `#C19A3D`/`#E8C766` only as accent (logo, ranking numbers, author CTA). Navy `#0B2230` for text/footer. **Gold text on white uses the darker `#8A6D1F`** — `#C19A3D` (2.6:1) and `#E8C766` (1.6:1) fail contrast on white; see [01-TOKENS.md](frontend/01-TOKENS.md).
- **Type:** Playfair Display (display/headlines), Be Vietnam Pro (UI), Noto Serif (chapter reading). All subset for Vietnamese.
- **Feel:** premium editorial, calm, book-like. Animation serves reading, never fights it. (Per frontend-design + taste-skill: one strong direction, no generic AI look, no purple gradients, no glassmorphism spam.)
- **Tokens first** (design-system skill): color, type scale, spacing (4pt grid), radius, shadow, motion durations/easings defined once in Figma variables → CSS variables → Tailwind theme. No hard-coded values in components.

## 2. Which skill governs what

| Skill | Governs |
|---|---|
| frontend-design | Overall aesthetic direction, typography, anti-generic rules |
| ui-ux-pro-max | Layout patterns per screen type, color/typography pairing checks, UX rules |
| taste-skill | Visual polish bar, spacing rhythm, detail quality |
| design-system | Tokens, primitive components, consistency |
| emil-design-eng | Micro-interactions, hover/press states, small delightful details |
| animate + choreograph | Animation timing, easing, sequencing, entrance choreography |
| animation-performance | 60fps rules: transform/opacity only, no layout thrash, GPU budget |
| gestures + mobile-native | Touch: swipe chapter change, pull patterns, bottom nav, safe areas |
| react-best-practices + composition-patterns | Component structure, server/client split, composition over props-drilling |
| react-view-transitions | Page-to-page transitions (cover → story detail morph) |
| web-design-guidelines | Accessibility, focus states, contrast, semantic HTML |

## 3. Screen-by-screen plan

### Reader screens
| Screen | Layout | Technique | Animation |
|---|---|---|---|
| Home (Figma done) | Hero + genre chips + trending grid + ranking rail + latest updates + author banner | ISR page; primitives: CoverCard, RankingList, Chip | Hero: slow gold particle drift (canvas, desktop only, pauses off-screen); cards fade-up staggered on scroll (IntersectionObserver, once); cover hover lift+shadow (desktop) |
| Genre / Tag browse | Filter bar (genre 2-level, status, sort) + cover grid | URL-driven filters (shareable), skeleton grid | Filter change: grid cross-fade, no layout jump |
| Story detail | Cover left, meta, stats, chapter list, reviews | View Transition: cover morphs from grid into detail header | Cover morph (shared element); chapter list rows hover slide; rating stars fill on hover |
| Chapter reader | Single column, max 720px, font/size/theme controls, paragraph comments | Theme: light/sepia/dark; progress bar; tap edges / swipe for next chapter (mobile); each paragraph rendered with its stable paragraph ID so comments anchor to it | **Almost none by design:** page turn = soft fade/slide 180ms; progress bar smooth; comment drawer slides in. Reading comfort > effects |
| Bookshelf | Tabs: reading / favorites / history, progress bars | Client state synced to API | Item remove: collapse animation; progress bar animates on load |
| Search | Instant results dropdown + full results page | Debounced, keyboard navigable | Dropdown fade+rise 150ms |
| Profile / Auth | Clean forms, social login later | Inline validation | Field error shake (subtle), success check draw |

### Author Studio
| Screen | Layout | Technique | Animation |
|---|---|---|---|
| Dashboard | Stat cards (reads, followers, chapters), chart, recent comments | Chart lib lightweight, data from API | Numbers count up once; chart draws in |
| Story/chapter editor | Rich text, autosave, word count, schedule publish | Autosave debounce, draft state | Save indicator pulse; publish success confetti-free check |
| Chapter manager | Table, drag reorder | Optimistic UI | Row drag lift shadow |

### Staff / Admin
| Screen | Layout | Technique | Animation |
|---|---|---|---|
| Moderation queue | Queue list + detail pane, approve/reject/hide | Keyboard shortcuts (A/R), capability-gated UI | Item slides out on action, next slides in |
| Admin dashboard | KPI cards, charts, user/role management, config, audit log | Dense data tables, filters | Minimal: state changes only. Admin = speed, not show |

## 4. Animation system (global rules)

- **Durations:** micro 120–180ms, standard 220–300ms, page transition 300–400ms. Nothing over 500ms except hero ambience.
- **Easing:** ease-out for entrances, ease-in for exits, spring only for playful micro-interactions (like button).
- **Properties:** transform + opacity only (animation-performance). No animating width/height/top.
- **Signature moments (only 3):** (1) hero gold particle drift, (2) cover morph grid→detail, (3) like/bookmark burst. Everything else quiet. Restraint = premium.
- **Mobile:** heavy effects off (no particles, no tilt), gestures on (swipe chapter, bottom nav), respect safe areas.
- **Accessibility:** `prefers-reduced-motion` disables all non-essential animation; focus-visible rings sea-blue; contrast AA minimum.
- **Loading:** skeletons matching final layout (no spinners on content pages), optimistic UI for like/bookmark/follow.

## 5. Responsive rules

- Mobile-first. Breakpoints: phone <640, tablet 640–1024, laptop >1024.
- Phone: bottom nav (Home/Genre/Shelf/Me), cover grid 3 cols, reader full-bleed.
- Laptop: top nav, cover grid 5–6 cols, ranking rail beside grid, reader chapter list sidebar.
- Touch targets ≥44px; reader controls reachable by thumb.

## 6. Component inventory (build order after approval)

1. Tokens + primitives: Button, Chip, Input, CoverCard, RankingList, Skeleton, Modal, Drawer, Toast.
2. Layout: Header, BottomNav, Footer.
3. Domain: StoryGrid, ChapterList, CommentThread, ReaderControls, StatCard, DataTable.
4. Pages compose the above — no page-level custom styling.

Each component = one micro-module per workflow doc, tested + Figma-compared before PASS.

## 7. Figma work remaining (design phase)

Order: Story detail → Chapter reader → Genre browse → Bookshelf → Author Studio → Staff queue → Admin dashboard. Each: laptop + phone frame, using homepage tokens. Owner approves each group before next.

## 8. Decisions for owner

1. Hero particles: keep subtle gold drift, or fully static hero?
2. Reader themes: light/sepia/dark all three at launch?
3. Cover art style for placeholder/demo: typographic gradient covers (current) until authors upload real covers?

## 9. Render logic

Principle: **render on server what Google + first paint need; render on client only what the user touches.** Every page declares its mode; no accidental full-CSR pages.

| Page | Mode | Why | Cache |
|---|---|---|---|
| Home, Genre, Ranking | ISR 60s | Same for everyone, SEO, fast | Cloudflare CDN + Next ISR |
| Story detail | ISR 300s + client islands (bookmark, follow, rating) | SEO + personal state | ISR; islands fetch per user |
| Chapter reader | ISR, on-demand revalidation only | SEO, rendered once, served from cache | Re-rendered only on publish/edit (webhook); long `Cache-Control` for a future CDN |
| Search results | SSR (query in URL) | Shareable, indexable | Short cache 30s |
| Bookshelf, Profile | CSR behind auth | Personal, no SEO | No shared cache |
| Author Studio, Staff, Admin | CSR behind auth + capability gate | Tools, dense interaction | No shared cache |

Mechanics:
- **Streaming SSR:** shell + skeleton first, slow sections (comments, recommendations) stream in — first paint never waits for the slowest query.
- **Minimal client components:** server components render HTML and ship no component JS; only interactive parts are client components (like button, reader controls). Note the App Router always ships the React/Next.js runtime (typically ~80–100 KB gzipped), so pages are never zero-JS. Chapter page budget: **first-party JS < 50 KB gzipped on top of the runtime**, checked in CI with a bundle-size report.
- **Data fetching:** server components call Rust API directly (internal network); client islands call `/api/v1` with typed client generated from OpenAPI. One contract, no hand-written fetch shapes. **At most one personal request per page**, skipped entirely for guests (no session cookie); shared data (comment counts, rating summary) uses separate publicly cacheable calls.
- **Prefetch policy:** automatic link prefetch is **off** for lists and grids (cover cards, ranking rows, chapter lists); links prefetch on hover/touch start instead. The only automatic prefetch is the next chapter at 70% scroll in the reader. Reason: default viewport prefetch multiplies requests per visitor (ARCHITECTURE §6.1 rule 2).
- **Cache invalidation:** chapter publish/edit → the worker (job `chapter.published`, BACKEND §5) calls the Next.js revalidation webhook for the story, chapter and home pages, purges the same URLs at Cloudflare, then warms them before follower notifications go out (ARCHITECTURE §6.1 rule 3). The webhook is authenticated with a shared secret from env. ISR cache is on local disk for one VPS; a shared cache handler (Redis, ADR-027) is required before running a second Next.js copy. Rankings are precomputed by the worker every 10 minutes (ADR-012) and read as data, not computed per request.
- **Images:** covers are converted to WebP in 3 sizes once, at upload (background job). Next.js runtime image optimization is **off** (`unoptimized` / custom loader picking the right pre-made size) so the 1-CPU frontend never resizes images per request. Lazy below fold, priority only hero/first row.
- **Fonts:** self-hosted, subset Vietnamese, `font-display: swap`, preload Playfair + Be Vietnam Pro only.
- **Failure states:** every data section has skeleton → content / empty / error-with-retry. API down ≠ blank page: ISR serves last good version.
