# Design Direction — Approved 2026-12-19

Owner decision: **Prototype P "Vòng Vô Cực" (Infinity Orbit)** is the main
frontend design direction. This resolves ROADMAP §5 option B (coded
prototypes) for the homepage; remaining screens will be prototyped in the
same language for owner approval before production code.

Reference implementation: `prototypes/homepage-p-vong-vo-cuc.html`
(single self-contained file, logo embedded).

## Concept

The brand mark is the hero. Eight featured covers travel along an infinity
(lemniscate) orbit around the real logo (gold/teal infinity + open book +
crane). No other platform has this hero because it is derived from our own
symbol.

- Covers scale/fade with orbit depth and fade out while crossing the center.
- Moving the pointer away from the center speeds the orbit up; hovering a
  cover enlarges it and swaps the featured title/author/rating under the logo.
- Intro curtain with the logo, then masked word-by-word headline reveal.
- Editorial paper background with animated film grain, hairline rules,
  mono letter-spaced metadata labels, pill navigation.
- Scroll-triggered staggered reveals for cards, rankings and update rows;
  reading-progress bar; magnetic/spring hover states.
- Mobile-first responsive: bottom navigation on phones, top navigation on
  laptops.

## Visual system

- Colors: paper `#F3EFE6`, ink `#14181B`, sea teal `#0B5A68` (primary
  accent), gold `#B98A2E` / `#8A6D1F` (secondary accent, text-safe on paper),
  navy `#0B2230` for dark surfaces. Gold/white/sea-blue brand family.
- Type: **Noto Serif Display** (display, incl. italic accent line — replaces Instrument Serif, which has no Vietnamese glyphs; owner decision 2026-12-19, ADR-028), Be Vietnam Pro
  (UI/body, full Vietnamese diacritics), IBM Plex Mono (metadata labels).
  Self-host Vietnamese subsets in production.
- Motion: CSS transitions + requestAnimationFrame, strong ease-out
  `cubic-bezier(0.22, 1, 0.36, 1)`, ~1.25s for large moves; respect
  `prefers-reduced-motion`.

## Rejected directions (kept for the record)

Sixteen homepage prototypes were reviewed (A–P): premium editorial,
immersive fantasy, modern Korean, ink-wash, starry night, living bookshelf,
landscape painting, galaxy, open book, river of words, reading lamp, sword
aura, and three editorial-magazine variants inspired by studying
bxh.lightnovel.vn's techniques (arc carousel, masked reveals, grain).
The owner rejected imitation and chose the original infinity-orbit concept.

## Approved screens (2026-12-19, owner-reviewed one by one)

Each screen carries one original idea derived from the brand/product —
the owner's anti-imitation review rule. Reference files in `prototypes/`:

- `homepage-p-vong-vo-cuc.html` — Infinity Orbit hero (above).
- `story-detail.html` — "Mạch truyện" (story thread): 842 chapters on an
  infinity curve with plot milestones, gold progress segment, a light pulse
  traveling the thread; 3D tilt cover with shine sweep; count-up stats.
- `reader.html` — "Sợi chỉ vô cực" (infinity thread): reading progress as a
  curved thread rail with a traveling light dot; paragraph comments;
  Giấy/Vàng/Đêm themes; font-size controls; drop cap.
- `genre.html` — "Chòm sao thể loại" (genre constellation): genres as stars
  sized by story count, linked by constellation lines, click to filter.
- `bookshelf.html` — "Kệ sách sống" (living bookshelf): only the 5 most
  recently read books on the shelf, spines fill gold by reading progress,
  hover pulls a book out (static slot wrapper prevents hover flicker);
  the rest of the library (100-book demo) is a searchable/sortable grid.
- `author-studio.html` — "Bàn viết sống" (living writing desk): editor with
  live word count vs 2,000-word goal, autosave state, per-chapter reader
  heat chart, publish toast.
- `admin.html` — "Phòng điều hành" (control room): count-up KPIs, 24h reads
  chart drawn in, moderation queue with in-place approve/reject (staff use
  the same queue with limited capabilities, fully audited), live activity
  feed.

## Next

Fold the approved system into `docs/frontend/` tokens/components, then
Phase 3 module split (`work/BOARD.md`, ADR-034) and the M0 walking skeleton per
`docs/ROADMAP.md`. No production code before those gates.
