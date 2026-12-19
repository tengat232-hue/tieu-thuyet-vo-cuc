# 01 — Design Tokens

Status: DRAFT for owner approval. Source of truth after approval: Figma variables → exported to CSS variables → Tailwind theme. Components use **semantic tokens only**, never primitives or raw values.

Contrast ratios below are calculated (WCAG 2.x). AA requires 4.5:1 for normal text, 3:1 for large text (≥ 24px regular or ≥ 18.66px bold) and for UI parts (borders, icons, focus rings).

> **Superseded in part (2026-12-19, ADR-028):** the approved Infinity Orbit direction ([DESIGN-DIRECTION.md](../DESIGN-DIRECTION.md), `prototypes/`) replaces the palette and typography below. Production tokens = prototype values with the accessibility corrections in [report 01 §3](../../reports/01-requirements-review.md). Spacing, radius, elevation and motion-duration scales here remain the base unless a prototype contradicts them.

## 1. Color

### 1.1 Primitives

| Token | Hex | Notes |
|---|---|---|
| `sea-50` | `#E9F5F6` | tinted backgrounds, selected rows |
| `sea-100` | `#CDE8EB` | hover backgrounds |
| `sea-300` | `#5FB8C0` | accents on dark backgrounds |
| `sea-600` | `#0E7C86` | primary actions — white text on it 4.95:1 ✅ |
| `sea-800` | `#0B5A68` | primary hover/pressed, links — 7.85:1 on white ✅ |
| `gold-200` | `#F3E3B0` | soft highlight backgrounds |
| `gold-400` | `#E8C766` | accent on navy/dark only — 9.95:1 on navy ✅, **1.64:1 on white ❌** |
| `gold-500` | `#C19A3D` | brand gold — **decorative only on white (2.64:1 ❌)**; fine on navy (6.19:1) |
| `gold-700` | `#8A6D1F` | **gold for text on white** — 4.9:1 ✅ |
| `gold-800` | `#7A5F18` | gold text on sepia — 5.1:1 on `#F4ECD8` ✅ (`gold-700` is only 4.16:1 there) |
| `navy-900` | `#0B2230` | body text, footer — 16.33:1 on white ✅ |
| `ink-600` | `#5A6B72` | secondary text — 5.55:1 ✅ |
| `ink-500` | `#6B7A80` | placeholder, disabled text — 4.45:1 (placeholder/disabled only, never body) |
| `line-200` | `#DDE4E7` | dividers, card borders (decorative) |
| `line-400` | `#7E8C93` | input borders — 3.5:1 on white ✅ (UI parts need ≥ 3:1) |
| `paper-0` | `#FFFFFF` | base |
| `paper-50` | `#F7F9FA` | page background behind cards |
| `danger-700` | `#B42318` | errors — 6.57:1 ✅ |
| `warning-700` | `#C2410C` | warnings — 5.18:1 ✅ |
| `success-700` | `#1E7B4B` | success — 5.26:1 ✅ |

**Gold rule (fixes a contrast problem in the original plan):** ranking numbers, author CTA text and any gold *text* on white use `gold-700`. `gold-500` is allowed only for non-text decoration (logo mark, ornaments, rank #1–3 medal fill with a navy numeral on top, star fills next to a numeric rating). On navy surfaces (footer, hero overlay) use `gold-400`.

### 1.2 Semantic tokens (light UI)

| Token | Value | Use |
|---|---|---|
| `bg/page` | `paper-50` | page background |
| `bg/surface` | `paper-0` | cards, sheets, nav |
| `bg/subtle` | `sea-50` | selected/active backgrounds |
| `bg/inverse` | `navy-900` | footer, hero band, toasts |
| `text/primary` | `navy-900` | body, headings |
| `text/secondary` | `ink-600` | meta (author, counts, dates) |
| `text/muted` | `ink-500` | placeholders, disabled |
| `text/link` | `sea-800` | inline links |
| `text/accent` | `gold-700` | ranking numbers, author CTA |
| `text/on-primary` | `paper-0` | text on sea-600 |
| `text/on-inverse` | `paper-0` / accent `gold-400` | text on navy |
| `action/primary` | `sea-600` → hover/pressed `sea-800` | primary buttons |
| `action/secondary` | border `sea-600`, text `sea-800` | outline buttons |
| `border/default` | `line-200` | cards, dividers |
| `border/input` | `line-400` | form fields |
| `focus/ring` | `sea-600`, 2px + 2px offset (`paper-0` gap) | every focusable element |
| `status/*` | `danger-700`, `warning-700`, `success-700` | with icon, never color alone |

### 1.3 Reader themes (chapter page only)

| Token | Light | Sepia | Dark |
|---|---|---|---|
| `reader/bg` | `#FFFFFF` | `#F4ECD8` | `#14181B` |
| `reader/text` | `#0B2230` (16.3:1) | `#3B2F20` (11.1:1) | `#D6D3CC` (11.9:1) |
| `reader/meta` | `#5A6B72` (5.6:1) | `#5C4B37` (7.1:1) | `#9AA3A8` (7.0:1) |
| `reader/link` | `#0B5A68` | `#0B5A68` (6.7:1) | `#5FB8C0` (7.7:1) |
| `reader/accent` | `#8A6D1F` (4.9:1) | `#7A5F18` (5.1:1) | `#E8C766` (10.9:1) |
| `reader/comment-badge` | `sea-50` bg / `sea-800` text | `#EADFC4` / `#5C4B37` | `#22303A` / `#5FB8C0` |

Dark reader text is deliberately off-white (`#D6D3CC`), not pure white, to reduce glare in long reading sessions. Site UI outside the reader stays light in v1 (a full dark site is a later decision).

## 2. Typography

Fonts (self-hosted, Vietnamese subset, `font-display: swap`): **Playfair Display** (display), **Be Vietnam Pro** (UI), **Noto Serif** (reading). Only Playfair 700 and Be Vietnam Pro 400/600 are preloaded; Noto Serif loads on the reader page only.

Vietnamese stacks diacritics above and below letters (ẫ, ặ, ở): line heights are ≥ 1.3 for headings and ≥ 1.6 for body so marks never collide.

| Token | Font | Size phone / laptop | Line height | Weight | Use |
|---|---|---|---|---|---|
| `display-xl` | Playfair | 32 / 48 px | 1.2 | 700 | home hero title |
| `display-lg` | Playfair | 26 / 36 px | 1.25 | 700 | story title on detail page |
| `heading-lg` | Playfair | 22 / 28 px | 1.3 | 700 | section titles ("Truyện đang hot") |
| `heading-md` | Be Vietnam Pro | 18 / 20 px | 1.4 | 600 | card titles, panel titles |
| `heading-sm` | Be Vietnam Pro | 16 / 16 px | 1.4 | 600 | list titles, table headers |
| `body-md` | Be Vietnam Pro | 15 / 16 px | 1.6 | 400 | UI body text |
| `body-sm` | Be Vietnam Pro | 13 / 14 px | 1.5 | 400 | meta, captions |
| `label` | Be Vietnam Pro | 14 / 14 px | 1.3 | 600 | buttons, chips, tabs |
| `numeral-rank` | Playfair | 28 / 32 px | 1 | 700 | ranking numbers (`text/accent`) |
| `reading` | Noto Serif | 18 px default (16–26 adjustable) | 1.75 default (1.5–2.0) | 400 | chapter text |

Minimum text size anywhere: 13px. No all-caps on Vietnamese text (it strips readability of diacritics); use weight instead.

## 3. Spacing (4pt grid)

`space-1` 4 · `space-2` 8 · `space-3` 12 · `space-4` 16 · `space-5` 20 · `space-6` 24 · `space-8` 32 · `space-10` 40 · `space-12` 48 · `space-16` 64 · `space-20` 80

Rhythm: inside a component 4–16; between related components 16–24; between page sections 48 (phone) / 80 (laptop).

## 4. Layout grid

| Breakpoint | Width | Columns | Gutter | Side margin | Content max |
|---|---|---|---|---|---|
| phone | < 640 | 4 | 16 | 16 | 100% |
| tablet | 640–1024 | 8 | 20 | 24 | 100% |
| laptop | > 1024 | 12 | 24 | auto | 1200px |

Reader column: 680px max (≈ 65–75 characters of Vietnamese at 18px), independent of the 12-col grid.

## 5. Radius, shadow, borders

| Token | Value | Use |
|---|---|---|
| `radius-sm` | 6px | chips, inputs, small buttons |
| `radius-md` | 10px | buttons, cards |
| `radius-lg` | 16px | modals, drawers, sheets |
| `radius-cover` | 4px | book covers (books have sharp-ish corners) |
| `radius-full` | 999px | avatars, pills, badges |
| `shadow-1` | `0 1px 2px rgb(11 34 48 / .06), 0 1px 3px rgb(11 34 48 / .08)` | resting cards |
| `shadow-2` | `0 4px 12px rgb(11 34 48 / .10)` | hover lift, dropdowns |
| `shadow-3` | `0 12px 32px rgb(11 34 48 / .16)` | modals, drawers |
| `shadow-cover` | `0 2px 4px rgb(11 34 48 / .12), 2px 0 0 rgb(11 34 48 / .06) inset` | book covers (spine hint) |

Shadows are navy-tinted, never pure black.

## 6. Motion

| Token | Value | Use |
|---|---|---|
| `duration-micro` | 150ms | hover, press, toggles |
| `duration-standard` | 250ms | dropdowns, drawers, tabs |
| `duration-page` | 350ms | view transitions (cover morph) |
| `ease-out` | `cubic-bezier(0.22, 1, 0.36, 1)` | entrances |
| `ease-in` | `cubic-bezier(0.55, 0, 1, 0.45)` | exits |
| `ease-standard` | `cubic-bezier(0.4, 0, 0.2, 1)` | state changes |
| `spring-playful` | stiffness 400, damping 22 | like/bookmark burst only |

With `prefers-reduced-motion: reduce`: all durations → 0 except opacity fades ≤ 150ms; particles, morphs and bursts off.

## 7. Z-index layers

`base 0 · sticky 10 (headers, reader toolbar) · dropdown 20 · drawer 30 · modal 40 · toast 50`

## 8. Iconography

One icon set, outline style, 1.5px stroke, 20px default (24px in bottom nav), `currentColor`. Every icon-only button has a Vietnamese `aria-label`.

## 9. Naming in Figma

Variables: `color/semantic/text/primary`, `space/4`, `radius/md`. Components: `Button/Primary/Md/Default`. Frames: `<group>/<screen>/<phone|laptop>/<state>` e.g. `reader/chapter/phone/dark`.
