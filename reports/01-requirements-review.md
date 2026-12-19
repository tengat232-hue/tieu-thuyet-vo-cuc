# 01 — Requirements review against the architecture

- Status: DONE (decisions recorded; items marked **OWNER** need the owner's choice)
- Agent: Claude Code (Opus 5.5)
- Date: 2026-12-19
- Inputs: `docs/REQUIREMENTS.md` (commit `48ac2b5`), `docs/DESIGN-DIRECTION.md`, `prototypes/*.html` (scanned for libraries, techniques, fonts and colors — code not read line by line), existing architecture set and ADR-001…027.

## 1. Verdict

The architecture holds. No requirement forces a change of stack or structure (modular monolith, Rust + Next.js, PostgreSQL, sessions, capabilities, structured chapters, jobs). The requirements add features and a new visual system; four points conflict with existing decisions or with the requirement's own rules and are flagged below. New decisions: ADR-028…033.

## 2. Conflicts (flagged, not silently resolved)

| # | Requirement | Conflicts with | Decision / recommendation | Owner? |
|---|---|---|---|---|
| C1 | §1 "novel/**comic** platform" | ADR-008, 04-READER §7 ("text-first, no images in chapters"), disk budget | **v1 = text novels only.** Comics (image chapters) need R2 storage + CDN (one 50-page chapter ≈ 5–15 MB; 136 GB disk fills fast) and a separate image reader. Planned as a later release (ADR-033). The block format can gain an `image` block type then without breaking existing chapters | **OWNER** — confirm comics after launch |
| C2 | §5 queue holds "new stories/**chapters**" | DOMAIN §3.2: only an author's first story is reviewed; trusted authors publish instantly | Pre-review becomes an admin setting `moderation.prereview` = `untrusted` (default: stories and chapters of authors without an approved story) · `all` · `none` (ADR-031). Pre-reviewing **every** chapter would delay publishing, break "publish in one action" (§4) and the new-chapter spike flow | **OWNER** — confirm default `untrusted` |
| C3 | §2 "Four roles" | DOMAIN §2 had five (reader, author, moderator, admin, **owner**) | Product roles are exactly four: reader, author, staff, admin. "Moderator" becomes the staff bundle `staff-moderation`. The owner is an **admin with an `is_owner` flag** (bootstrap by CLI, cannot be demoted or removed) — a safety property, not a fifth role (ADR-030) | no (resolved within the requirement) |
| C4 | §1 "Vietnamese text must render correctly everywhere" | DESIGN-DIRECTION display font **Instrument Serif** | Instrument Serif ships only `latin` + `latin-ext` (checked against Google Fonts): stacked-tone letters (ể ế ự ữ ặ …, U+1EA0–1EF9) are missing and fall back to another font, so headlines like "Tiểu Thuyết Vô Cực" mix two typefaces. The prototypes contain 122–210 such characters per screen. Replace with a display serif that has a `vietnamese` subset and an italic: **Noto Serif Display** (closest high-contrast look), Cormorant Garamond, Newsreader or Fraunces (all verified to include `vietnamese`) | **OWNER** — pick the replacement (visual decision) |

## 3. Design-system corrections (no owner choice needed, ADR-028)

| Item | Prototype value | Measured | Production value |
|---|---|---|---|
| Gold text on paper `#F3EFE6` | `#8A6D1F` ("text-safe") | **4.27:1** — fails AA for normal text | `#785C17` (5.48:1) for text; `#8A6D1F` allowed for large text (≥ 24 px / 18.66 px bold) |
| Brand gold `#B98A2E` on paper | decorative | 2.72:1 | decoration only (as intended); on navy it passes (5.24:1) |
| Muted text `#7A7568` on paper | metadata labels | **4.0:1** — fails | `#6A655A` (5.05:1) |
| Teal `#0B5A68` on paper / paper on teal | accent, buttons | 6.84:1 | unchanged ✅ |
| Reader Đêm (night) `#C9D2D8` on `#10161A` | | 11.89:1 | unchanged ✅ |
| Reader Vàng (sepia) `#3A2E1C` on `#EFE3C8` | | 10.39:1 | unchanged ✅ |
| Fonts from `fonts.googleapis.com` | external | — | self-hosted Vietnamese subsets (REQUIREMENTS §1, privacy, CSP) |
| Logo embedded as base64 in every page (~100 KB each) | | — | one SVG/WebP asset, cached immutably |

`docs/frontend/01-TOKENS.md` (palette and type) is superseded by DESIGN-DIRECTION + these corrections; component, screen, reader and copy specs stay valid where they don't contradict the approved prototypes.

## 4. New features absorbed into the design (no conflict)

| Requirement | Where it lands |
|---|---|
| Follow **authors** with new-chapter notifications (§2, §3) | `community.author_follows`; notify fan-out includes author followers |
| Bookmark in the reader (§3) | `library.bookmarks` (chapter + paragraph, optional note) |
| "Mạch truyện" plot milestones (§3) | `catalog.story_milestones`: author marks chapters as milestones in Studio; without milestones the thread shows chapter ticks only; one cacheable `GET /stories/{slug}/thread` + personal progress from `story-state` |
| Rankings weekly / monthly / all-time by reads **with movement** (§3) | ranking snapshots keep `previous_rank`; kinds `hot` (trending on home), `weekly`, `monthly`, `all_time` |
| Per-chapter reader heat — re-reads (§4) | `chapter_stats_daily.rereads` (reads by logged-in readers who had read the chapter before) |
| Comments inbox + reply as author (§4) | Studio comments inbox moves into the MVP; replies carry an author badge |
| Control room: readers online, reads today, live feed (§5) | ADR-032: in-process presence counter + polling every 15 s; no WebSockets in v1 |
| Announcement banner (§5) | `settings` key `announcement` + public cached endpoint |
| Copyright takedown path (§6) | report reason `copyright` with a public request form, admin `takedown` action (hides with legal reason, notifies author, audit) |
| Bookshelf fast with 100+ books (§3) | server-side search/sort with cursor pagination; the living shelf = 5 most recent, one small query |
| Monetization later behind a flag (§7) | already DOMAIN §6 / ADR-023 |

## 5. Engineering rules for the approved motion (ADR-029)

The prototypes are vanilla CSS/JS with SVG and `requestAnimationFrame` — a good basis. Production rules so motion stays smooth on mid-range phones and within budgets: animate only `transform`/`opacity`; every animation loop pauses when off-screen or when the tab is hidden; `prefers-reduced-motion` disables orbit, grain and travelling lights; film grain is a static texture (or stepped ≤ 12 fps), never a full-screen filter; `backdrop-filter` only on small fixed bars, not on scrolling areas; each signature effect is its own lazily loaded client component, so the chapter page stays within its JS budget.

## 6. Owner decisions

**Answered 2026-12-19:** C1 yes (comics after launch), C2 yes (`untrusted`), C4 **Noto Serif Display**. Still open: real domain for the CDN; monetization timing.

Original questions:

1. **C1** — comics after launch (text-only v1)?
2. **C2** — default `moderation.prereview = untrusted`?
3. **C4** — replacement display font (Noto Serif Display recommended).
4. Still open from before: real domain for the CDN; monetization timing.
