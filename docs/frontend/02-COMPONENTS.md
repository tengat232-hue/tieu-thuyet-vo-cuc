# 02 — Component Specifications

Status: DRAFT for owner approval. Each component below becomes one micro-module (`FE-xxx`) in `MODULES.md`. Specs describe **anatomy, variants, states, behaviour and accessibility** — the contract a module is tested against. Implementation is left to the executor agent.

Common rules for every component:
- Uses semantic tokens from [01-TOKENS.md](01-TOKENS.md) only.
- Every interactive element: visible focus ring (`focus/ring`), hover (pointer devices only), pressed, disabled; touch target ≥ 44×44px.
- Every data-driven component defines **loading (skeleton), empty, error** states.
- All visible strings come from the UI dictionary ([05-COPY-AND-STATES.md](05-COPY-AND-STATES.md)), never hardcoded.
- Server component by default; client component only where noted (⚡).

---

## A. Primitives

### Button ⚡ (when it has a click handler)
- **Variants:** `primary` (sea-600 fill), `secondary` (outline), `ghost` (text only), `accent` (navy fill + gold-400 text — author CTA only), `danger` (danger-700, staff/admin only).
- **Sizes:** `sm` 36px high (desktop dense UIs only), `md` 44px, `lg` 52px (hero/primary CTA).
- **Anatomy:** optional leading icon · label · optional trailing icon. Icon-only variant is square and requires `aria-label`.
- **States:** default, hover (bg darkens one step), pressed (scale 0.98, `duration-micro`), focus, disabled (40% opacity, `aria-disabled`), loading (spinner replaces leading icon, label stays, width locked so it doesn't jump, clicks ignored).
- **Rules:** max one `primary` per view region. Rendered as `<a>` when it navigates, `<button>` when it acts.

### Chip
- **Variants:** `filter` (toggle, ⚡), `tag` (link to tag page), `status` (Đang ra / Hoàn thành / Tạm ngưng — read-only).
- **Size:** 32px visual height, 44px hit area via padding.
- **Selected (filter):** `bg/subtle` + sea-800 text + check icon; `aria-pressed="true"`.
- Genre chip row on phone scrolls horizontally with edge fade; no wrapping beyond 2 rows on laptop.

### Input / Textarea / Select ⚡
- Label always visible above the field (no placeholder-as-label). Optional helper text below.
- 44px high, `border/input`, `radius-sm`. Focus: border sea-600 + focus ring.
- **Error:** danger-700 border + icon + message below, linked with `aria-describedby`; message appears on blur or submit, not while typing the first time.
- Password field: show/hide toggle (`aria-label` "Hiện mật khẩu"/"Ẩn mật khẩu").
- Textarea for comments: auto-grows to 6 lines, then scrolls; character counter appears at 80% of the limit.

### CoverCard
- **Anatomy:** cover image (2:3 ratio, `radius-cover`, `shadow-cover`) · title (2 lines max, ellipsis) · author (1 line, `text/secondary`) · meta row: rating ★ 4.6 · chapter count or status chip.
- **Variants:** `grid` (vertical), `list` (horizontal: 72×108 cover left, text right, + latest chapter + updated time), `compact` (cover + title only, for rails).
- **Cover fallback:** typographic cover — gradient from the story's genre color pair, title in Playfair, author name small; generated server-side as SVG so it's never blank.
- **Hover (laptop only):** lift `translateY(-4px)` + `shadow-2`, `duration-micro`. No hover effects on touch.
- **Link:** the whole card is one link (title is the accessible name); no nested interactive elements.
- **View transition:** cover image carries `view-transition-name: cover-<storyId>` for the grid → detail morph.
- **Loading:** grey 2:3 block + 2 text bars. Never shows layout shift when images load (fixed aspect ratio).

### RankingList
- **Anatomy (row):** rank numeral (`numeral-rank`, `text/accent`) · compact cover 48×72 · title · author · metric (e.g. "12,4K lượt đọc tuần này").
- Rank 1–3: numeral sits on a `gold-500` medal shape with navy numeral (decorative gold, readable number).
- **Tabs above (⚡):** Hot · Tuần · Tháng · Đề cử. Switching tabs cross-fades the list (opacity only).
- Shows top 10; "Xem bảng xếp hạng" link to full page.

### Rating ⚡ (input) / RatingDisplay
- Display: 5 stars (gold-500 fill, partial fill for decimals) **plus the numeral** ("4,6") and count ("(1.203)") — stars never carry meaning alone.
- Input: 5 radio buttons styled as stars, arrow keys move, hover previews fill. After submit: stars "fill" sequentially (≤ 300ms total).

### Tabs ⚡
- Underline style; active = sea-800 text + 2px sea-600 underline sliding between tabs (transform only).
- Proper `role="tablist"`, arrow-key navigation. Tab state mirrored in URL (`?tab=`) when it changes page content.

### Skeleton
- `bg/subtle`-tinted blocks matching final layout exactly. Shimmer is a slow opacity pulse (1.5s), disabled under reduced motion.

### Modal ⚡
- Centered on laptop (max 560px), full-height bottom sheet on phone.
- Focus trapped; Esc / backdrop click closes (except destructive confirmations); returns focus to the trigger.
- Enter: fade + rise 8px, `duration-standard`, `ease-out`.

### Drawer ⚡
- Right side on laptop (400px), bottom sheet on phone with drag handle; swipe down to close.
- Used for: paragraph comments, reader settings, chapter list in reader, filters on phone.

### Toast ⚡
- Bottom center (phone, above bottom nav) / bottom left (laptop). Navy bg, white text, optional action ("Hoàn tác").
- Auto-dismiss 4s (10s if it has an action: "Hoàn tác" is promised for 10 s); pauses on hover/focus; `role="status"` (or `alert` for errors).
- Max 1 visible; new ones replace.

### Avatar, Badge, Divider, Tooltip
- Avatar: circle, 24/32/48/96px, initials fallback on sea-100. Author verified badge: small gold-700 check.
- Badge: counts (comments, notifications), `radius-full`, caps at "99+".
- Tooltip: desktop hover/focus only, never holds essential info.

### LoadMore (pagination)
- Cursor pagination → a "Xem thêm" button at the list end, plus auto-load when it scrolls into view **only** on browse pages (never in comments, to keep the page stable). URL stores the cursor so Back returns to the same place.

---

## B. Layout

### Header
- **Laptop:** logo (left) · nav: Trang chủ, Thể loại, Bảng xếp hạng, Mới cập nhật · search field (expands on focus to 400px) · Viết truyện (accent button) · avatar menu / Đăng nhập.
- **Phone:** logo · search icon (opens full-screen search) · avatar/login. Navigation lives in BottomNav.
- Sticky; hides on scroll down, reappears on scroll up (transform only). Height 64 laptop / 56 phone.

### BottomNav (phone only)
- 4 items: Trang chủ · Thể loại · Tủ sách · Tôi. Icon 24px + label 12px. Active: sea-800 + filled icon.
- Respects safe-area inset. Hidden on the chapter reader (reader has its own toolbar).

### Footer
- Navy (`bg/inverse`), gold-400 logo, links: Giới thiệu, Điều khoản, Chính sách bảo mật, Liên hệ, Dành cho tác giả. Minimal on phone.

### Page shells
- `ReaderShell` (public pages: Header + content + Footer + BottomNav).
- `ChapterShell` (reader: no header/footer/bottom nav; top + bottom reader toolbars).
- `StudioShell` / `StaffShell` / `AdminShell` (left sidebar on laptop, collapsible; top bar with role badge; phone: sidebar becomes a drawer). Studio is usable on phone; Staff/Admin are laptop-first but must not break on phone.

---

## C. Domain components

| Component | Contains | Notes |
|---|---|---|
| `StoryGrid` | CoverCard grid + LoadMore | 3 cols phone, 4 tablet, 6 laptop (5 when ranking rail is beside it) |
| `StoryHeader` | cover, title, author, status, genres/tags, stats, primary actions | see story detail screen |
| `ChapterList` ⚡ | volumes (collapsible) → chapters: number, title, date, "Mới" badge (< 48h), read marker | sort asc/desc toggle; jump-to-chapter input for long lists; virtualized above 500 rows |
| `ChapterContent` | chapter title, paragraphs with stable IDs, end-of-chapter block | server-rendered; zero client JS itself |
| `ParagraphCommentMarker` ⚡ | small count bubble at paragraph end | hidden when count = 0 except on hover/tap of the paragraph; opens comment drawer |
| `CommentThread` ⚡ | comment, replies (1 level), like, report, sort (Mới nhất/Hay nhất) | optimistic like; author/staff badges |
| `ReaderToolbar` ⚡ | top: back, story title, chapter list, settings · bottom: prev, progress, next | auto-hides while reading; tap center to toggle |
| `ReaderSettings` ⚡ | font size, line height, width, font, theme | see [04-READER.md](04-READER.md) |
| `ProgressRing` | % read of a story | bookshelf items |
| `StatCard` | label, value, delta vs previous period, sparkline | Studio/Admin; value counts up once |
| `DataTable` ⚡ | sortable columns, filters, row selection, bulk actions, sticky header | Staff/Admin; keyboard row navigation |
| `AuditEntry` | actor, action, target, time, before/after diff (expandable) | Admin audit log |
| `CapabilityGate` | renders children only if the user has the capability | UI hint only; the API is the real check |
| `EmptyState` | illustration (simple line art), title, text, optional action | copy in 05 |
| `ErrorState` | icon, message, "Thử lại" | shows request ID for support |
