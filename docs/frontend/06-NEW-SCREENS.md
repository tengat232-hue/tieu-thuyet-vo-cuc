# 06 — Screens without a prototype: design briefs

Status: PROPOSED (2026-12-25). The owner decides on the **prototype**, not on this text. Until a prototype is approved, the page module of its screen does not start.

One section is one task for a design AI; the text to paste is in [HAND-OVER.md](../release-1/HAND-OVER.md) §5. Read §1 and your own section only.

| # | Screen | File to make | Module |
|---|---|---|---|
| 2 | Rankings | `prototypes/rankings.html` | UI-01 |
| 3 | Search | `prototypes/search.html` | UI-02 |
| 4 | Author page | `prototypes/author.html` | UI-03 |
| 5 | Notifications | `prototypes/notifications.html` | UI-06 |
| 6 | Account pages | `prototypes/account.html` | UI-07 |
| 7 | Legal and error pages | `prototypes/legal.html` | UI-07 |
| 8 | Moderation queue | `prototypes/moderation.html` | UI-10 |

## 1. The same for all

**One idea per screen.** Every approved screen has one idea of its own, taken from our mark: the infinity thread, the open book, the crane. Each section below names it. The rest of the page is quiet: paper, thin lines, much space. A second effect on the same screen is a fault. Nothing is copied from another site.

**Colours:** the column "Giấy" of [FE-01](../../work/specs/FE-01.md) §"Colours", under the same names. Gold text is `accent` `#7A5F18`; the light gold `#B98A2E` is for lines and shapes only. These screens have **one** theme. Vàng and Đêm belong to the reader.

**Type:** Noto Serif Display for titles and large numbers, Be Vietnam Pro for the rest, IBM Plex Mono for small labels. These names replace the Playfair of 01-TOKENS §2; its sizes stay. Line height at least 1.3 for titles, 1.6 for text. No capitals for whole Vietnamese words. Nothing smaller than 13 px.

**Sizes:** 390 px and 1440 px are shown, 320 px must not break. Content at most 1,200 px wide. Touch targets at least 44 px. Phone: bottom navigation; laptop: top navigation, both as in `story-detail.html`.

**Movement:** only `transform`, `opacity` and the drawing of a line; `cubic-bezier(0.22, 1, 0.36, 1)`; at most 900 ms, once, when it becomes visible. With `prefers-reduced-motion` the end state is there at once.

**Words:** [05-COPY-AND-STATES.md](05-COPY-AND-STATES.md). The reader is "bạn". Errors say what happened and what to do.

**Only data that exists.** The brief lists it. No invented numbers, no "đang có 1.203 người xem" that no server counts.

**Each prototype shows**, through a small bar at the bottom that is not part of the design: full, empty, loading (grey blocks of the final size), error, and the special states of its section. Test data: titles of 1 word and of 12 words, all with accents; covers made with CSS, no foreign pictures.

**Ready when:** the idea is visible within one second on the phone as well; everything works with the keyboard, with a visible focus ring; contrast at least 4.5; no horizontal scrolling at 320 px; with script switched off the text and the links are still there.

## 2. Rankings: "Sợi thứ hạng"

`/bang-xep-hang/[ky]`, five kinds as links: **Hot · Tuần · Tháng · Mọi thời đại · Truyện mới**.

**Idea.** On the left of the list runs a narrow band of threads. Each thread leads from the old place of a story to its present one. A climb is seen before it is read: the thread of a story that rose from 9 to 2 crosses the others.

```
Phone                                Laptop
┌────────────────────────────┐       hôm qua   hôm nay
│ Bảng xếp hạng              │       1 ─────────── 1  [bìa] Kiếm Tôn Vô Cực      giữ hạng
│ Hot  Tuần  Tháng  …        │       2 ──╮  ╭───── 2  [bìa] Trăng Trên Đỉnh Mây  ▲ 7
│ Tính lúc 16:50 · so với    │       3 ──╰╮╭╯───── 3  [bìa] …                    ▼ 1
│ hôm qua                    │       …    ╭╯
│ ╲ 1 [bìa] Tên truyện       │       9 ───╯
│ ╱   Tác giả · 12,4K lượt   │
│     ▲ tăng 7 hạng          │
└────────────────────────────┘
```

- **Data:** place, card (title, author, cover, chapters, status), number of the kind, movement (+n, −n, 0, new), time of the computation, what it is compared with (Hot: hôm qua; Tuần and Mọi thời đại: 7 ngày trước; Tháng: 30 ngày trước). Old place = place + movement.
- **Thread:** cubic curve from `(0, middle of the old row)` to `(w, middle of the new row)`, both control points at `w/2`. `w` = 96 px on a laptop, 28 px on a phone. All rows have the same height, so it is computed on the server and needs no script. A story from outside the list comes from the lower edge.
- **Colours:** up `action`, down `text-2`, same `line`, new: gold with a small circle at its beginning. Pointer or focus on a row: its thread becomes 3 px thick, the others fade to 25%.
- **Never by colour or thread alone:** each row also says "tăng 7 hạng", "giảm 1 hạng", "giữ hạng" or "Mới".
- Threads for the first 20 places; places 21 to 100 are rows with the words only. Places 1 to 3 have a larger cover and the number in 48 px. No medals.
- Movement: the threads are drawn once from left to right, 700 ms, 30 ms apart.
- **Special states:** first day without comparison (no band, text "Chưa có gì để so sánh"); 3 stories in total; equal places never happen.

## 3. Search: "Dò theo sợi chỉ"

Field in the header, full screen on phones, page `/tim-kiem?q=`.

**Idea.** The search text stands large at the top of the page, underlined by the gold thread. The same thread underlines the matching words in every result: the eye follows it down the page.

```
 kiem ton                                   ← 48 px, gold thread below
 12 truyện · Sắp xếp: Liên quan nhất ▾ · Thể loại ▾ · Tình trạng ▾
 [bìa]  Kiếm Tôn Vô Cực                     ← "Kiếm Tôn" underlined
        ‾‾‾‾‾‾‾‾
        Mộc Lan · 356 chương · Đang ra
        Hai dòng giới thiệu…
```

- **Data:** at most 8 suggestions (cover, title, author); on the page results with positions of the matching words, `didYouMean`, "Xem thêm".
- Underline 2 px, slightly curved, 4 px below the base line, so that ạ, ụ and g are not touched. Not a coloured background: it makes accents hard to read.
- **Corrected result:** "Không có kết quả đúng cho 'kiem tom'. Đang hiện kết quả cho **kiếm tôn**."
- **While typing:** list under the field, first entry not chosen; arrow keys, Enter, Escape. Empty field: the last 8 searches with a button to remove them. On a phone the field is at the top and the list fills the screen; the keyboard hides nothing.
- **Nothing found:** "Không tìm thấy truyện cho 'xyz'", three hints (ít từ hơn, bỏ dấu, tên tác giả), then genres as chips. No sad picture.
- **Special states:** search is busy (503): "Tìm kiếm đang quá tải. Thử lại sau vài giây." with a button; a query of 100 characters; a title that contains `<b>`.

## 4. Author page: "Chuỗi vòng"

`/tac-gia/[author]`.

**Idea.** The works of an author hang on one thread, and each work is a loop of it. A finished story is a closed loop. **A story still being written stays open at its end.** The page tells what the author has finished without a single number.

```
 Mộc Lan                                    ← 48 px
 Hai dòng giới thiệu của tác giả.
 5 truyện · 1.204 chương · 2,3M lượt đọc · 812 theo dõi      [Theo dõi]

 ───∞────────∞∞∞∞──────∞∞──────⊂            ← one loop per story
   Tên A      Tên B      Tên C    Tên D (đang ra)

 Tất cả truyện   [grid of covers, newest first]
```

- **Data:** pen name, text about the author, visible stories (card), sum of the reads, followers, own follow state (members only, loaded later). No picture of the author in Release 1: the first letter of the name in the display type stands on paper.
- Width of a loop: 36 + 18·log₁₀(chapters) px, height half of it, at most 12 loops, the ones with the newest chapter; then "và 7 truyện nữa". Order from left to right as in the list, newest first.
- Each loop is a link with the name of the story. On a phone the thread hangs down on the left, and the names stand beside the loops, at least 56 px apart.
- Finished: closed line. Ongoing: opening of 60° with a small gold dot at the end. Paused: opening without the dot. The words "Hoàn thành", "Đang ra", "Tạm ngưng" stand under each name.
- **Special states:** one story; author without a visible story ("Tác giả chưa có truyện nào được đăng"); own page (link to the Studio instead of "Theo dõi"); guest presses "Theo dõi" (goes to the login and comes back).

## 5. Notifications: "Hạc đưa tin"

`/thong-bao` and the bell.

**Idea.** The crane of our mark brings the news. An unread line has a small folded paper crane in gold on its left. When it is read, the crane opens its wings and stays as a thin grey outline. Nothing blinks and nothing flies across the page.

```
 Thông báo                       Đánh dấu đã đọc tất cả
 Hôm nay
 ⟡ Kiếm Tôn Vô Cực có 10 chương mới                16:20
   Chương 41 đến 50                             [Đọc tiếp]
 Hôm qua
 ◇ Truyện "Trăng Trên Đỉnh Mây" đã được duyệt      21:05
```

- **Data:** three kinds only. *New chapters* (story, first, last), *decision* (action, target, reason text), *message of the site*. Time, read or not. Likes and replies do not exist in Release 1.
- The crane is an own drawing of at most 12 lines, 24 px, folded and open. It is decoration (`aria-hidden`); unread is also said in words: "chưa đọc", and by a heavier title.
- A decision against the reader is written calmly: what was decided, why, what can be done now. Never red, never who decided.
- The bell shows a number, "99+" at most.
- **Special states:** hidden story (line without a link: "Truyện này không còn khả dụng"); 150 entries; everything read ("Bạn đã đọc hết tin"); nothing at all ("Theo dõi một truyện để nhận tin khi có chương mới").

## 6. Account pages: "Trang sách đầu tiên"

`/dang-ky`, `/dang-nhap`, `/xac-minh-email`, `/quen-mat-khau`, `/dat-lai-mat-khau`, `/tai-khoan`, `/tai-khoan/bao-mat`, `/tai-khoan/xoa`.

**Idea.** A reader opens the book. On a laptop the page is an open book: the form on the right side, on the left one sentence in the display type about what this step gives the reader. The step from register to "check your mail" is one turned page. On a phone there is only the right side: the form begins at the top, and nothing stands before it.

| Page | Left side | Right side |
|---|---|---|
| Đăng ký | "Mỗi độc giả có một kệ sách riêng." | e-mail, password, name in the address (`handle`), tick for the terms |
| Kiểm tra email | "Một lá thư đang tới." | address, "Gửi lại" with the waiting time, "Sai email?" |
| Đăng nhập | "Chào bạn trở lại." | e-mail, password, "Quên mật khẩu?" |
| Mã xác thực | "Thêm một lớp khóa." | code of 6 digits, "Dùng mã khôi phục" |
| Xác minh email | "Chỉ còn một bước." | **one button** "Xác nhận email của tôi"; opening the page does nothing |
| Mật khẩu mới | "Chọn một chìa khóa mới." | new password |

- **The code is one field** with wide letter spacing, not six: pasting and password managers must work.
- Password: at least 8 characters is all that is asked. No bars, no "phải có ký tự đặc biệt".
- Errors stand at their field, with an icon and words. Waiting time as a countdown: "Thử lại sau 1 phút 30 giây".
- "Quên mật khẩu" always answers: "Nếu địa chỉ này có tài khoản, một lá thư đang được gửi tới." No hint whether the address exists.
- `/tai-khoan` has no book. One quiet column: Hồ sơ, Mật khẩu, Bảo mật, Trở thành tác giả, Xóa tài khoản. No page for reader settings or mail settings in Release 1.
- `/tai-khoan/bao-mat`: three steps, one at a time: QR code with the key as text; enter a code; keep the recovery codes ("Sao chép", "Lưu thành tệp", tick "Tôi đã lưu các mã này").
- `/tai-khoan/xoa`: three short lists: *mất ngay*, *ở lại không kèm tên bạn*, *có thể quay lại đến ngày …*. The handle must be typed. The button is `danger` and never the first thing in focus.
- **Special states:** captcha appears after the third failure without moving the button by more than its own height; suspended account (reason and end); unconfirmed account (logged in, with a line "Xác nhận email để bình luận"); link used or too old; registration closed.

## 7. Legal and error pages: "Lề sách" and "Sợi chỉ đứt"

`/dieu-khoan`, `/quyen-rieng-tu`, `/ban-quyen`, 404, no longer available, 500, maintenance.

**Idea, legal pages.** They read like a chapter, and the margin explains. Beside each paragraph stands in the margin what it means in one short sentence: "Nói ngắn gọn: truyện của bạn vẫn là của bạn." Text 18 px, column at most 680 px; on a phone the margin note stands above its paragraph with a gold line on the left. At the top: version and date, contents as links. The margin notes carry the sentence "Phần tóm tắt không thay thế điều khoản."

**The texts themselves are the owner's.** The prototype uses clearly marked samples ("[bản nháp, chờ duyệt]"). It invents no address, company or law.

**Copyright form:** who you are, which work, which addresses here (up to 10), why it is yours, tick for the truth of it. After sending: case number and "Chúng tôi trả lời qua email". On an error nothing typed is lost.

**Idea, error pages.** The thread that runs through the site breaks here: a horizontal gold thread with a gap in the middle, and in the gap the sentence.

| Case | Sentence | Way on |
|---|---|---|
| 404 | "Sợi chỉ đứt ở đây." + "Không tìm thấy trang bạn cần." | search field, Trang chủ, Bảng xếp hạng |
| no longer available | "Nội dung này không còn khả dụng." No reason, no name | search field |
| 500 | "Đã có lỗi xảy ra." + number of the request | Thử lại |
| maintenance | "Vô Cực đang được chăm sóc. Quay lại sau ít phút." | none; one file without any other file |

All of them work without script. The maintenance page works when nothing but nginx runs.

## 8. Moderation queue: "Sợi thời hạn"

`/kiem-duyet`. Laptop first; it must not break on a phone. Language of `admin.html`.

**Idea.** Each case has a thread that burns down. Its length is the time that is left of the time the case had: `(due − now) / (due − created)`. The list is sorted by due time, so the shortest threads are at the top, and the staff member sees where to begin.

```
┌ Hàng đợi (42) ────────────────┬ Trăng Trên Đỉnh Mây ─────────── Bạn giữ mục này: 4:12 ┐
│ ▸ Bình luận · quấy rối   6 báo cáo │ Truyện mới · gửi lúc 14:05 · còn 9 giờ 40 phút          │
│   ━━╸                    còn 48 ph │ [bìa]  tác giả, thể loại, giới thiệu, chương 1        │
│   Truyện mới                       │ Trước đây với tác giả này: 2 duyệt, 1 từ chối           │
│   ━━━━━━━━━━━━╸         còn 9 g 40 │ ───────────────────────────────────────────────────── │
│   …                                │ [Duyệt  A] [Từ chối  R] [Ẩn  H]          ? phím tắt    │
└────────────────────────────────────┴────────────────────────────────────────────────────────┘
```

- **Data:** kind, target, number of reports, reasons, due time, who has claimed it, the content, the last 10 decisions about the same author. **Never the names of those who reported.**
- Thread 3 px high: `action` above 25%, gold below 25%, `danger` when overdue, always with the words "còn 48 phút" or "quá hạn 12 phút". It is drawn once per minute; it does not flicker.
- Reported text: blurred, "Bấm để xem"; as plain text; links cannot be clicked.
- Reject and hide open a list of reasons **in place**, not in a window: choose with 1 to 9, optional note "chỉ nội bộ, tác giả không thấy". Below it the text the author will get.
- After a decision the line goes and the next one opens; "Hoàn tác" for 10 s with a visible countdown.
- **Special states:** another person has the case ("Hà đang xử lý, còn 3 phút"; buttons off); own claim lost; content changed since it was opened ("Nội dung vừa thay đổi. Xem lại trước khi quyết định."); staff without the second factor (link to its setup); only the buttons for one's own rights; nothing to do ("Hàng đợi trống. Không còn mục nào cần xử lý.").

**Reasons, proposed for CN-03** (the code is stored, the author reads the text):

| Code | Text for the author | Used for |
|---|---|---|
| `spam` | Quảng cáo hoặc nội dung lặp lại | all |
| `harassment` | Xúc phạm hoặc quấy rối người khác | all |
| `hate` | Kích động thù ghét | all |
| `violence` | Bạo lực vượt quá giới hạn cho phép | all |
| `sexual` | Nội dung tình dục không được phép | all |
| `minors` | Nội dung gây hại cho trẻ em | all |
| `copyright` | Có dấu hiệu vi phạm bản quyền | story, chapter |
| `not_ready` | Truyện chưa đủ nội dung để đăng | story review |
| `wrong_info` | Tên, bìa, thể loại hoặc giới thiệu chưa đúng với truyện | story review |
| `other` | Vi phạm quy định cộng đồng | all; the note is required |

## 9. Differences from older documents

| Older text | Now |
|---|---|
| 03-SCREENS §1: `/bang-xep-hang?ky=` | one address per kind, as in UI-01, so each page can be cached |
| 03-SCREENS §2.7: card of 420 px with the logo | §6 |
| 03-SCREENS §2.8: picture, reader and mail settings, list of devices | not in Release 1 |
| 03-SCREENS §2.9: likes, "Lan và 12 người khác" | not in Release 1 |
| 02-COMPONENTS, RankingList: gold medals, 4 tabs with "Đề cử" | §2: no medals, five kinds |
| 05-COPY §2: 12,4N and 1,2Tr; FE-02: 12,4K and 1,2M | **the owner chooses** with the first prototype. Recommended: 12,4K and 1,2 triệu. "N" is not understood by everyone |
