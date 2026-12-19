# 03 — Screens, Routes and Wireframes

Status: DRAFT for owner approval. Wireframes are structure only (what goes where, in what order); visual design is done in Figma using [01-TOKENS.md](01-TOKENS.md). Each screen lists its route, render mode (see FRONTEND-PLAN §9), data it needs, states and key interactions. Endpoint names are decided in Phase 2 (API contract); here data is described by content.

## 1. Sitemap and routes

URLs are Vietnamese, lowercase, no diacritics (good for sharing and SEO). Slugs are generated from titles (`Kiếm Tôn Vô Cực` → `kiem-ton-vo-cuc`); story IDs are not in URLs, slugs are unique and old slugs redirect (301) after a rename.

| Route | Screen | Render | Auth |
|---|---|---|---|
| `/` | Home | ISR 60s | — |
| `/the-loai` | All genres | ISR 60s | — |
| `/the-loai/[genre]` | Genre browse (filters in query string) | ISR 60s (unfiltered), SSR (filtered) | — |
| `/the/[tag]` | Tag browse | same as genre | — |
| `/bang-xep-hang` | Rankings (`?ky=tuan|thang|hot`) | ISR 60s | — |
| `/moi-cap-nhat` | Latest updates | ISR 60s | — |
| `/tim-kiem?q=` | Search results | SSR, cache 30s | — |
| `/truyen/[story]` | Story detail | ISR 300s + islands | — |
| `/truyen/[story]/chuong-[n]` | Chapter reader | ISR on-demand | — |
| `/tac-gia/[author]` | Author public profile | ISR 300s | — |
| `/dang-nhap`, `/dang-ky`, `/quen-mat-khau`, `/dat-lai-mat-khau` | Auth | static + client form | guest |
| `/tu-sach` | Bookshelf (`?tab=dang-doc|yeu-thich|lich-su`) | CSR | reader |
| `/tai-khoan` | Profile & settings | CSR | reader |
| `/thong-bao` | Notifications | CSR | reader |
| `/studio` … | Author Studio | CSR | author |
| `/kiem-duyet` … | Staff moderation | CSR | staff capability |
| `/quan-tri` … | Admin | CSR | admin capability |

Studio, staff and admin pages are `noindex`. A logged-out user hitting an auth page is sent to `/dang-nhap?tiep=<path>` and returned after login.

---

## 2. Reader screens

### 2.1 Home `/`

**Laptop**
```
┌──────────────────────────────────────────────────────────────────────┐
│ LOGO  Trang chủ  Thể loại  BXH  Mới cập nhật   [🔍 Tìm truyện…] [Viết truyện] (👤) │
├──────────────────────────────────────────────────────────────────────┤
│ HERO (navy band, gold particles)                                       │
│  Featured story: big cover │ title (display-xl), synopsis 3 lines,    │
│  genres, [Đọc ngay] [+ Tủ sách]                   ○ ○ ● ○  (4 slides)  │
├──────────────────────────────────────────────────────────────────────┤
│ [Tiên hiệp] [Kiếm hiệp] [Ngôn tình] [Đô thị] [Huyền huyễn] … (chips)   │
├───────────────────────────────────────────────┬──────────────────────┤
│ Truyện đang hot                       Xem thêm › │ BẢNG XẾP HẠNG         │
│ [cov][cov][cov][cov][cov]                       │ [Hot|Tuần|Tháng]      │
│ [cov][cov][cov][cov][cov]                       │ 1 ▣ Title · 12,4K     │
├───────────────────────────────────────────────┤ 2 ▣ Title · 10,1K     │
│ Mới cập nhật                                    │ … 10                  │
│ list rows: cover · title · latest chapter · 5 phút trước               │
├───────────────────────────────────────────────┴──────────────────────┤
│ Đọc tiếp (logged in only: up to 4 stories with progress)               │
│ Truyện mới đáng chú ý (new-story boost)  [cov]×6                       │
│ Đã hoàn thành  [cov]×6                                                 │
│ AUTHOR BANNER (navy): "Viết truyện của bạn" + [Bắt đầu viết]           │
│ FOOTER                                                                 │
└──────────────────────────────────────────────────────────────────────┘
```

**Phone:** header (logo · 🔍 · 👤) → hero (static image, no particles, swipeable) → genre chips (horizontal scroll) → "Đọc tiếp" (logged in) → Hot (3-col grid, 6 items) → BXH (top 5 + tabs) → Mới cập nhật (list, 8 rows) → Mới đáng chú ý (horizontal rail) → Hoàn thành (rail) → author banner → BottomNav.

- **Data:** featured stories, genres, hot list, ranking top 10 × 3 periods, latest updates, new-story boost list, completed list. Personal "Đọc tiếp" fetched client-side after load (page stays cacheable).
- **States:** ISR always has a last good version; per-section error shows a compact ErrorState without breaking the page.
- **Interactions:** hero auto-advances every 7s, pauses on hover/focus and when off-screen; carousel has prev/next buttons and dots with labels.

### 2.2 Genre / tag browse `/the-loai/[genre]`

```
Laptop                                          Phone
┌──────────────────────────────────────────┐   ┌──────────────────────┐
│ Breadcrumb: Trang chủ › Thể loại › Tiên hiệp│   │ Tiên hiệp        ⚙ Lọc │
│ Tiên hiệp (heading)  1.240 truyện          │   │ [sub-genre chips →]   │
│ Sub-genres: [Tất cả][Tu chân][Hồng hoang]  │   │ Sắp xếp: Mới cập nhật▾ │
├──────────┬───────────────────────────────┤   │ [cov][cov][cov]        │
│ FILTERS  │ Sort: Mới cập nhật ▾  ▦ ☰       │   │ [cov][cov][cov]        │
│ Trạng thái│ [cov][cov][cov][cov][cov]      │   │ …                      │
│ ○ Tất cả │ [cov][cov][cov][cov][cov]      │   │ [Xem thêm]             │
│ ○ Đang ra│ …                              │   └──────────────────────┘
│ ○ Hoàn thành                               │   ⚙ Lọc opens a bottom-sheet
│ Độ dài   │ [Xem thêm]                     │   with the same filters +
│ Thẻ (tag search)                           │   [Áp dụng] button
└──────────┴───────────────────────────────┘
```
- Filters: sub-genre, status, length (< 100 / 100–500 / > 500 chapters), tags (multi), sort (Mới cập nhật, Đọc nhiều, Đánh giá cao, Mới đăng). All in the URL.
- Grid/list view toggle (remembered locally).
- Filter change: grid cross-fades, scroll position kept at the top of the results.
- Empty: "Không có truyện phù hợp" + [Xóa bộ lọc].

### 2.3 Story detail `/truyen/[story]`

**Laptop**
```
┌──────────────────────────────────────────────────────────────────────┐
│ Breadcrumb                                                             │
│ ┌────────┐  Kiếm Tôn Vô Cực                        (display-lg)        │
│ │ COVER  │  Tác giả: Mộc Lan ✓   ·  [Đang ra]                          │
│ │ 2:3    │  [Tiên hiệp] [Kiếm hiệp]  #tu-luyen #trung-sinh             │
│ │ morph  │  ★ 4,6 (1.203)  ·  356 chương  ·  1,2M lượt đọc  ·  8,4K theo dõi │
│ └────────┘  [Đọc từ đầu] [Đọc tiếp chương 57]  [♡ Tủ sách] [🔔 Theo dõi] │
├──────────────────────────────────────────────┬───────────────────────┤
│ [Giới thiệu] [Danh sách chương] [Đánh giá] [Bình luận]  (tabs)          │
│ Synopsis (expand/collapse after 6 lines)       │ Về tác giả (card)     │
│                                                │ Truyện cùng tác giả   │
│ Chapter list: Quyển 1 ▾                        │ Độc giả cũng đọc      │
│  Ch.1 Tên chương ............ 12/03/2026       │ [cov][cov][cov]       │
│  Ch.2 …                        ✓ đã đọc        │                       │
│  [Sắp xếp ↑↓] [Đi tới chương: ___]             │                       │
└──────────────────────────────────────────────┴───────────────────────┘
```
**Phone:** cover (centered, 160px wide) over a blurred-cover background band → title, author, status, stats in one row → sticky bottom action bar: [♡] [🔔] [Đọc tiếp — chương 57] (primary, wide) → tabs → content. Sidebar sections move below the tabs.

- **Data:** story meta, stats, volumes/chapters (metadata only, paginated for very long lists), rating summary, reviews (paginated), author card, related stories. **Islands (client):** bookshelf/follow state, user's rating, read markers, "Đọc tiếp" target — all from **one** personal request, made only when a session cookie exists (guests make no personal request). Rating summary and comment counts come from the cached page or a shared cacheable call (ARCHITECTURE §6.1 rule 4).
- **Interactions:** cover morph from grid (View Transition, `duration-page`); bookshelf/follow optimistic with burst animation (signature moment 3); synopsis expand; tabs mirror `?tab=`.
- **States:** story hidden by moderation → 410 page "Truyện không còn khả dụng"; unknown slug → 404 with search box.
- **SEO:** `Book` structured data (name, author, genre, aggregateRating), canonical URL, Open Graph image = cover.

### 2.4 Chapter reader `/truyen/[story]/chuong-[n]`
Detailed in [04-READER.md](04-READER.md).

### 2.5 Search
- **Instant dropdown** (header field, ⚡): after 2 characters, debounce 200ms; up to 8 results grouped "Truyện" (cover thumb, title, author) and "Tác giả"; recent searches (local) when the field is empty; ↑↓ Enter Esc. Phone: full-screen overlay with the same content.
- **Results page** `/tim-kiem?q=kiem ton`: result count, filters (genre, status, sort: Liên quan nhất / Mới cập nhật / Đọc nhiều / Đánh giá cao), list-style CoverCards with the matched words highlighted. "Bạn có ý tìm: Kiếm Tôn?" when trigram fallback kicks in.
- **Empty:** "Không tìm thấy truyện cho 'xyz'" + suggestions (popular genres, top hot).

### 2.6 Bookshelf `/tu-sach`
```
┌──────────────────────────────┐
│ Tủ sách                       │
│ [Đang đọc] [Yêu thích] [Lịch sử]│
│ ┌──┐ Title                   │
│ │cv│ Đọc đến chương 57/356 ◔ │
│ └──┘ Có 3 chương mới  [Đọc tiếp]│
│ ┌──┐ …                        │
└──────────────────────────────┘
```
- Sorted by last read (Đang đọc), date added (Yêu thích), time (Lịch sử). "Chương mới" badge when unread chapters exist.
- Remove: swipe left (phone) or ⋯ menu → row collapses + toast "Đã xóa khỏi tủ sách · Hoàn tác".
- **Guest:** reading progress stored locally; banner "Đăng nhập để đồng bộ tủ sách trên mọi thiết bị". On login, local progress merges into the account (newer wins).
- Empty: "Tủ sách đang trống" + [Khám phá truyện hot].

### 2.7 Auth pages
- Single centered card (max 420px), logo above. Fields: email, password (+ display name on signup). Terms checkbox on signup.
- Inline validation on blur; server errors at the top of the form (generic for login: "Email hoặc mật khẩu không đúng" — never reveal which).
- Lockout after repeated failures shows the wait time. Social login buttons reserved (feature flag, off in v1).
- Success: check icon draws in, redirect to `tiep` target.

### 2.8 Profile & settings `/tai-khoan`
Sections: Hồ sơ (avatar, display name, bio) · Tài khoản (email, đổi mật khẩu) · Đọc (default reader settings, synced) · Thông báo (new chapters of followed stories, replies, author news) · Phiên đăng nhập (devices, log out others) · "Trở thành tác giả" (if not an author).

### 2.9 Notifications `/thong-bao`
List grouped by day: new chapter, reply to my comment, my comment liked (batched: "Lan và 12 người khác"), moderation result (authors). Unread dot; "Đánh dấu đã đọc tất cả". Header bell shows a badge count.

---

## 3. Author Studio `/studio`

```
Laptop (StudioShell)
┌────────────┬─────────────────────────────────────────────────────────┐
│ STUDIO     │ Tổng quan                         [7 ngày ▾]  [+ Truyện mới]│
│ Tổng quan  │ ┌─────────┐┌─────────┐┌─────────┐┌─────────┐             │
│ Truyện của tôi│Lượt đọc ││Theo dõi ││Bình luận││Đánh giá │ (StatCards)  │
│ Bình luận  │ │ 48,2K ▲12%││ 1.204 ▲3%││ 388   ││ ★ 4,6   │             │
│ Thống kê   │ └─────────┘└─────────┘└─────────┘└─────────┘             │
│ Cài đặt    │ Reads chart (line, 7/30/90 days)                          │
│            │ Bình luận mới (5, with reply shortcut)                    │
│ ← Về trang đọc│ Chương đã lên lịch (next 3)                           │
└────────────┴─────────────────────────────────────────────────────────┘
```

| Screen | Route | Content |
|---|---|---|
| Dashboard | `/studio` | as above; numbers count up once; chart draws in |
| My stories | `/studio/truyen` | table: cover, title, status, chapters, reads, last update, moderation state (Chờ duyệt / Đã duyệt / Bị từ chối + reason) |
| New / edit story | `/studio/truyen/moi`, `/studio/truyen/[id]` | title, synopsis (with counter), genres (max 2), tags (max 10, autocomplete), status, cover upload (crop to 2:3, preview as CoverCard, ≤ 5 MB, JPG/PNG/WebP) |
| Chapter manager | `/studio/truyen/[id]/chuong` | volumes + chapters table; drag to reorder (keyboard alternative: move up/down buttons); bulk publish/schedule; states: Bản nháp / Đã lên lịch (date) / Đã đăng |
| Chapter editor | `/studio/truyen/[id]/chuong/[cid]` | see below |
| Comments | `/studio/binh-luan` | comments on my stories, reply, pin, report |
| Stats | `/studio/thong-ke` | per story/chapter reads, retention (drop-off by chapter), follower growth |

**Chapter editor (laptop)**
```
┌──────────────────────────────────────────────────────────────────────┐
│ ← Chương   Kiếm Tôn Vô Cực / Chương 58     Đã lưu 10:42 ✓   [Xem trước] [Đăng ▾] │
├──────────────────────────────────────────────────────────────────────┤
│ Tiêu đề chương: [_____________________________]                       │
│ B I  H  ❝  —   ↶ ↷        (minimal toolbar: bold, italic, heading, quote, scene break) │
│                                                                        │
│  Writing area, Noto Serif 18px, 680px column (looks like the reader)   │
│                                                                        │
├──────────────────────────────────────────────────────────────────────┤
│ 3.214 chữ · Lời tác giả (optional note shown after the chapter)       │
└──────────────────────────────────────────────────────────────────────┘
```
- Autosave every 5s after typing stops + on blur; status "Đang lưu… / Đã lưu HH:mm / Lỗi lưu — Thử lại". Unsaved-changes warning on leave. Local draft backup so a lost connection never loses text.
- Paste from Word/Google Docs is cleaned to the allowed formatting (bold, italic, heading, quote, scene break).
- [Đăng ▾]: Đăng ngay · Lên lịch (date/time picker, Vietnam time) · Lưu nháp. Confirmation shows how the chapter number will appear.
- Editing a published chapter: warns "Sửa chương đã đăng sẽ tạo phiên bản mới; bình luận theo đoạn được giữ nguyên".
- First story of a new author: banner "Truyện đầu tiên sẽ được kiểm duyệt trước khi hiển thị (thường trong 24 giờ)".
- Phone: same editor, toolbar above the keyboard, preview as a full-screen toggle.

---

## 4. Staff — moderation `/kiem-duyet`

```
┌────────────┬──────────────────────────┬─────────────────────────────┐
│ KIỂM DUYỆT │ Hàng đợi (42)  [Loại ▾][Ưu tiên ▾] │ DETAIL                       │
│ Hàng đợi   │ ▸ Truyện mới · Tên truyện · 2h      │ Type · reported by · reason │
│ Báo cáo    │   Bình luận · "…" · 3 báo cáo · 20m  │ Content preview (sanitized) │
│ Đã xử lý   │   Chương · Tên chương · 1h           │ Context: story, author history│
│            │                                     │ [A Duyệt] [R Từ chối] [H Ẩn]  │
│            │                                     │ Reason (required for R/H) ▾  │
└────────────┴──────────────────────────┴─────────────────────────────┘
```
- Queue types: new story (first story of an author), reported comment, reported chapter/story, flagged account.
- Keyboard: J/K next/previous, A approve, R reject, H hide, ? shortcut help. Actions only shown if the staff member has the capability (`CapabilityGate`); every action requires a reason from a preset list (+ free text) and is written to the audit log.
- After an action the item slides out and the next one loads; "Hoàn tác" available for 10s.
- Two staff opening the same item: the second sees "Đang được xử lý bởi <tên>" (soft lock, 5 min).

---

## 5. Admin `/quan-tri`

| Screen | Route | Content |
|---|---|---|
| Dashboard | `/quan-tri` | KPIs: DAU, new users, reads, new chapters, queue size, error rate; 30-day charts |
| Users | `/quan-tri/nguoi-dung` | DataTable: search, filter by role/status; row → detail: profile, roles, sessions, history; actions: ban/unban (duration + reason), reset sessions |
| Roles & capabilities | `/quan-tri/vai-tro` | matrix: roles (rows) × capabilities (columns, grouped by area) with checkboxes; changes previewed as a diff and require re-authentication before saving |
| Rankings config | `/quan-tri/xep-hang` | weight sliders for the hot score, new-story boost days, pin/exclude stories; preview "top 10 with these weights" before saving |
| Feature flags | `/quan-tri/tinh-nang` | toggles: registration, comments, uploads, monetization (off), AI moderation (off); each toggle shows impact text and requires confirmation |
| Audit log | `/quan-tri/nhat-ky` | DataTable: time, actor, action, target; filter by actor/action/date; expandable before/after diff; export disabled (no bulk export by design) |

Admin design rule: dense, fast, minimal motion. Tables at `body-sm`, row height 44px, sticky header, filters persist in the URL.

---

## 6. System pages

| Page | Content |
|---|---|
| 404 | "Không tìm thấy trang" + search field + links to home/hot |
| 410 | "Nội dung không còn khả dụng" (moderated/deleted) |
| 429 | "Bạn thao tác quá nhanh, vui lòng thử lại sau X giây" (shown for edge/API limits) |
| 500 | "Đã có lỗi xảy ra" + Thử lại + request ID |
| Maintenance | static page served by Caddy when the app is down |
