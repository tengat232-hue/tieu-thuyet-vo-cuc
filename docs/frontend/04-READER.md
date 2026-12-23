# 04 — Chapter Reader Experience

Status: DRAFT for owner approval. The reader is the most-used screen and the main performance target (p95 < 800 ms, first-party JS < 50 KB gzipped on top of the Next.js runtime). Rule: **reading comfort beats effects.** The page is nearly motionless.

Route: `/truyen/{slug}/chuong-{n}` (folder `[story]/[chapter]`) · Render: ISR, on-demand revalidation only · Shell: `ChapterShell`.

## 1. Layout

```
Phone (toolbars visible)                 Phone (reading, toolbars hidden)
┌────────────────────────────┐           ┌────────────────────────────┐
│ ←  Kiếm Tôn Vô Cực    ☰  Aa │ top bar  │ ▔▔▔▔▔▔▔▔▔▔▔░░░░░░░░ (2px progress)│
├────────────────────────────┤           │                            │
│ Chương 58                   │           │ Text text text text text   │
│ Tên chương (heading)        │           │ text text text.        💬3 │
│ 3.214 chữ · 2 giờ trước     │           │                            │
│                             │           │ Text text text text text   │
│ Paragraph text, Noto Serif  │           │ text text text text text.  │
│ 18px, line height 1.75 …💬3 │           │                            │
│                             │           │                            │
├────────────────────────────┤           │                            │
│ ‹ Trước   ▬▬▬▬▬░░ 62%  Sau › │ bottom   │                            │
└────────────────────────────┘           └────────────────────────────┘

Laptop
┌──────────────────────────────────────────────────────────────────────┐
│ ← Kiếm Tôn Vô Cực / Chương 58                     ☰ Mục lục   Aa  ♡  │ (sticky, hides on scroll down)
├───────────────┬──────────────────────────────────┬───────────────────┤
│ (empty margin;│  Chương 58                        │ (empty margin;     │
│  chapter list │  Tên chương                       │  comment drawer    │
│  drawer opens │  680px text column                │  opens here)       │
│  here)        │  …                                │                    │
├───────────────┴──────────────────────────────────┴───────────────────┤
│                    END-OF-CHAPTER BLOCK (see §5)                       │
└──────────────────────────────────────────────────────────────────────┘
```

- Chapter header: "Chương 58" (label, `reader/meta`), chapter title (Playfair, 24–28px), meta line (word count · published time · optional author note link).
- Text: `reading` token, max width 680px, paragraphs separated by 1em, first-line indent off (web convention), scene breaks shown as a centered "⁂".
- Laptop margins stay empty; drawers open into them so the text column never moves.

## 2. Toolbars and navigation

| Action | Phone | Laptop |
|---|---|---|
| Show/hide toolbars | tap center third of the screen | always visible top bar; hides on scroll down, shows on scroll up |
| Next / previous chapter | bottom bar buttons; swipe left/right (horizontal swipe ≥ 80px, mostly horizontal, not while text is selected) | `→` / `←` keys; buttons in end block and top bar |
| Chapter list | ☰ → bottom sheet with search-by-number and current chapter highlighted | ☰ → left drawer |
| Settings | Aa → bottom sheet | Aa → popover |
| Back to story | ← | ← / breadcrumb |
| Scroll | native | native, `Space` / `Shift+Space` page |

- Chapter change animation: fade/slide 180ms (`ease-standard`); with reduced motion, instant.
- **Prefetch:** when the reader passes 70% of the chapter, the next chapter page is prefetched (one request, cached by ISR). Next navigation is then instant.
- Tap-on-edge navigation is **off** by default (too easy to trigger by accident while scrolling); available as a setting "Chạm cạnh màn hình để chuyển chương".
- Last chapter: "Sau" becomes "Hết chương mới nhất" (disabled) and the end block offers "Theo dõi để nhận thông báo chương mới".

## 3. Reader settings (Aa)

| Setting | Options | Default |
|---|---|---|
| Cỡ chữ (font size) | 16 – 26px, steps of 1 (− / + buttons and slider) | 18px |
| Giãn dòng (line height) | 1.5 · 1.75 · 2.0 | 1.75 |
| Độ rộng (width, laptop only) | Hẹp 560 · Vừa 680 · Rộng 800 | 680 |
| Phông chữ | Noto Serif (Có chân) · Be Vietnam Pro (Không chân) | Noto Serif |
| Nền (theme) | Sáng · Giấy cũ (sepia) · Tối — swatches | follows system (`prefers-color-scheme`) → Sáng or Tối |
| Căn lề | Trái · Đều (justify, with `hyphens: auto` off — Vietnamese syllables are short) | Trái |
| Chạm cạnh để chuyển chương | on/off | off |

- Settings apply instantly with a live preview of the current text (no reload).
- Stored in `localStorage` and applied **before first paint** by a tiny inline script in the head (sets CSS variables + theme class) so there is no flash of the wrong theme. Logged-in users also sync settings to their account (debounced), so a new device picks them up.
- Theme switch: background/text colors transition 250ms; reduced motion → instant.

## 4. Reading progress

- **Position** = chapter number + the ID of the first paragraph visible at the top of the viewport (stable paragraph IDs survive edits, so the position stays valid).
- Saved locally on every scroll stop (debounced 1s) and on page hide (`visibilitychange`). Logged-in: synced to the API at most once every 60s and on page hide (using a beacon so it survives tab close). Guests: local only, merged into the account on login (newest timestamp wins).
- On opening a chapter with saved progress: scroll to that paragraph and show a small toast "Tiếp tục từ chỗ bạn đọc dở" with "Về đầu chương".
- Story-level progress (for bookshelf and "Đọc tiếp"): highest chapter reached + position in it.
- Progress bar (2px, `reader/accent`) at the very top shows the position within the current chapter (transform: scaleX, no layout).
- A chapter counts as **read** (for the read marker and ranking read count) when the reader reaches 80% or spends ≥ 30s per 1,000 words — whichever first. From Release 1 the ranking read count needs 80% **and** a minimum reading time (ALGORITHMS §6); the read marker keeps the rule above. Counted at most once per chapter per day — per account for logged-in readers, per device + IP for guests — following the read-deduplication rule in ARCHITECTURE §8.

## 5. End-of-chapter block

```
┌──────────────────────────────────────────┐
│               ⁂                          │
│ Lời tác giả: "Cảm ơn mọi người…" (if any) │
│  [‹ Chương trước]     [Chương sau ›]      │  (primary = Chương sau)
│  ♡ Thêm vào tủ sách   🔔 Theo dõi          │
│  Đánh giá truyện: ☆☆☆☆☆                  │  (only if not rated yet, after ch. 3)
│  Bình luận chương (128) ▾                 │  (collapsed; loads on open)
└──────────────────────────────────────────┘
```

Chapter-level comments load only when opened (keeps the page light and cacheable).

## 6. Paragraph comments

- Each paragraph with comments shows a count bubble at its end (`reader/comment-badge`, `body-sm`). Paragraphs without comments show nothing — on hover (laptop) or long-press (phone) a faint "+" appears to start the first comment.
- Counts are loaded in **one small request per chapter** after first paint (a map of paragraph ID → count), so the cached HTML stays the same for everyone. The counts are the same for every reader, so this request is publicly cacheable (API in-process cache 30s + Cloudflare 30s) and works for guests too (ARCHITECTURE §6.1 rule 4).
- Tap bubble → comment drawer (right on laptop, bottom sheet ≈ 70% height on phone) showing the paragraph quoted at the top, then comments (sort: Hay nhất / Mới nhất), reply (one level), like, report.
- Writing requires login; guest tap on "Viết bình luận" → login sheet, returns to the same paragraph.
- Spoiler toggle: commenter can mark "Có tiết lộ nội dung" → text blurred until tapped.
- Global switch in settings: "Hiện bình luận theo đoạn" (on/off) for readers who want pure text.
- If a paragraph was deleted in a later chapter version, its comments stay reachable from the chapter comment list, labelled "Đoạn văn này đã được tác giả chỉnh sửa".

## 7. Performance and technical rules

- `ChapterContent` is a server component: the text arrives as HTML with **no client JS for the text itself**. Client components: toolbar, settings, progress, comment markers/drawer — each loaded lazily, drawer code only when first opened.
- No layout shift: toolbars overlay the text (fixed position), fonts use `size-adjust` fallbacks, comment bubbles are inline and reserve no space until counts arrive (they appear at paragraph ends without moving text).
- Text selection and copying are allowed (no anti-copy scripts — they hurt real readers and do not stop scrapers; scraping is handled at the edge).
- Works without JavaScript: text, chapter navigation links and chapter list are plain HTML links.
- Images inside chapters: not supported in v1 (text-first).

## 8. Accessibility

- Semantic structure: `<article>` per chapter, `<h1>` chapter title, `<p>` per paragraph, toolbar as `<nav>` with labels.
- Prev/next links have descriptive names ("Chương 57: Tên chương").
- Font size setting goes up to 26px and the layout respects browser zoom up to 200%.
- Every theme meets AA (see [01-TOKENS.md](01-TOKENS.md) §1.3). Focus ring visible in all three themes (sea-600 in light/sepia, sea-300 in dark).
- Screen readers: comment bubbles announce "3 bình luận cho đoạn này"; toolbars hidden visually remain reachable by keyboard (Tab shows them).
