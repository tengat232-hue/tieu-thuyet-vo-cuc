# 05 — UI Copy, States and Formatting

Status: DRAFT for owner approval. All UI text is Vietnamese and lives in one dictionary (keys in English, values in Vietnamese). This file defines the voice, the formatting rules and the starting dictionary. Components reference keys, never literal strings.

## 1. Voice

- Friendly, short, respectful. Address the reader as **"bạn"**; the site refers to itself as **"Vô Cực"** (never "chúng tôi" in UI microcopy, allowed in legal pages).
- Verbs first on buttons ("Đọc tiếp", "Lưu nháp"), no trailing punctuation on buttons and labels.
- Errors say what happened and what to do, never blame ("Không lưu được chương. Kiểm tra kết nối và thử lại.").
- No all-caps (see tokens §2). Sentence case for headings ("Truyện đang hot", not "Truyện Đang Hot").

## 2. Formatting rules (vi-VN)

| Item | Rule | Example |
|---|---|---|
| Numbers | `.` thousands separator, `,` decimal | 1.203 · ★ 4,6 |
| Compact numbers | `N` = nghìn, `Tr` = triệu, one decimal with comma, drop ",0" | 12,4N lượt đọc · 1,2Tr · 980 |
| Relative time | < 1 min "Vừa xong" · "5 phút trước" · "3 giờ trước" · "Hôm qua" · "4 ngày trước" · then date | |
| Date | `dd/MM/yyyy`; with time `HH:mm dd/MM/yyyy` (24h) | 19/12/2026 · 21:30 19/12/2026 |
| Time zone | All displayed times in Asia/Ho_Chi_Minh (UTC+7) regardless of the device; schedule pickers say "(giờ Việt Nam)" | |
| Chapter label | "Chương {n}" + optional ": {title}" | Chương 58: Kiếm khí |
| Plurals | Vietnamese has no plural forms — one string per key, number placed before the noun | 3 chương · 1 chương |
| Sorting text | Vietnamese collation (`vi` locale) so Đ sorts after D, accents grouped correctly | |

Example: `formatViews(128400)` returns `"128,4N"` (the WORKFLOW.md module example follows this table).

## 3. Starter dictionary

### Navigation & common
| Key | Vietnamese |
|---|---|
| `nav.home` | Trang chủ |
| `nav.genres` | Thể loại |
| `nav.rankings` | Bảng xếp hạng |
| `nav.latest` | Mới cập nhật |
| `nav.bookshelf` | Tủ sách |
| `nav.me` | Tôi |
| `nav.write` | Viết truyện |
| `nav.login` | Đăng nhập |
| `nav.signup` | Đăng ký |
| `nav.logout` | Đăng xuất |
| `common.seeMore` | Xem thêm |
| `common.loadMore` | Xem thêm |
| `common.retry` | Thử lại |
| `common.cancel` | Hủy |
| `common.save` | Lưu |
| `common.undo` | Hoàn tác |
| `common.close` | Đóng |
| `common.search.placeholder` | Tìm truyện, tác giả… |

### Story & reader
| Key | Vietnamese |
|---|---|
| `story.readFromStart` | Đọc từ đầu |
| `story.continue` | Đọc tiếp chương {n} |
| `story.addToShelf` / `story.inShelf` | Thêm vào tủ sách / Đã có trong tủ sách |
| `story.follow` / `story.following` | Theo dõi / Đang theo dõi |
| `story.status.ongoing` / `completed` / `paused` | Đang ra / Hoàn thành / Tạm ngưng |
| `story.tabs.about` / `chapters` / `reviews` / `comments` | Giới thiệu / Danh sách chương / Đánh giá / Bình luận |
| `story.stats.chapters` | {n} chương |
| `story.stats.reads` | {n} lượt đọc |
| `story.stats.followers` | {n} theo dõi |
| `story.newChapters` | Có {n} chương mới |
| `reader.prev` / `reader.next` | Chương trước / Chương sau |
| `reader.toc` | Mục lục |
| `reader.settings` | Cài đặt đọc |
| `reader.fontSize` / `lineHeight` / `width` / `font` / `theme` | Cỡ chữ / Giãn dòng / Độ rộng / Phông chữ / Nền |
| `reader.theme.light` / `sepia` / `dark` | Sáng / Giấy cũ / Tối |
| `reader.resume` | Tiếp tục từ chỗ bạn đọc dở |
| `reader.backToTop` | Về đầu chương |
| `reader.latestReached` | Bạn đã đọc đến chương mới nhất |
| `reader.followForNew` | Theo dõi để nhận thông báo khi có chương mới |
| `comment.write` | Viết bình luận |
| `comment.reply` | Trả lời |
| `comment.report` | Báo cáo |
| `comment.spoiler` | Có tiết lộ nội dung — chạm để xem |
| `comment.paragraphCount` | {n} bình luận cho đoạn này |
| `comment.sort.top` / `new` | Hay nhất / Mới nhất |

### Studio, staff, admin (selection)
| Key | Vietnamese |
|---|---|
| `studio.newStory` | Truyện mới |
| `studio.saveDraft` | Lưu nháp |
| `studio.publishNow` | Đăng ngay |
| `studio.schedule` | Lên lịch |
| `studio.saving` / `saved` / `saveFailed` | Đang lưu… / Đã lưu {time} / Không lưu được — Thử lại |
| `studio.firstStoryNotice` | Truyện đầu tiên của bạn sẽ được kiểm duyệt trước khi hiển thị (thường trong 24 giờ). |
| `studio.editPublishedWarning` | Sửa chương đã đăng sẽ tạo phiên bản mới. Bình luận theo đoạn vẫn được giữ. |
| `mod.approve` / `reject` / `hide` | Duyệt / Từ chối / Ẩn |
| `mod.reasonRequired` | Vui lòng chọn lý do |
| `mod.lockedBy` | Đang được xử lý bởi {name} |
| `admin.reauth` | Vui lòng nhập lại mật khẩu để xác nhận thay đổi quan trọng |

## 4. Empty states

| Where | Title | Text | Action |
|---|---|---|---|
| Bookshelf | Tủ sách đang trống | Lưu truyện bạn thích để đọc tiếp bất cứ lúc nào. | Khám phá truyện hot |
| Search | Không tìm thấy kết quả cho "{q}" | Thử từ khóa khác hoặc bỏ dấu. | Xem truyện hot |
| Filters | Không có truyện phù hợp | Thử bỏ bớt bộ lọc. | Xóa bộ lọc |
| Comments | Chưa có bình luận | Hãy là người đầu tiên chia sẻ cảm nghĩ. | Viết bình luận |
| Notifications | Chưa có thông báo | Theo dõi truyện để nhận tin chương mới. | — |
| Studio stories | Bạn chưa có truyện nào | Bắt đầu câu chuyện đầu tiên của bạn. | Tạo truyện mới |
| Moderation queue | Hàng đợi trống | Không còn mục nào cần xử lý. | — |

## 5. Error and system messages

| Situation | Message |
|---|---|
| Network lost | Mất kết nối. Đang thử lại… |
| Generic failure | Đã có lỗi xảy ra. Vui lòng thử lại. (Mã: {requestId}) |
| Rate limited (429) | Bạn thao tác quá nhanh. Vui lòng thử lại sau {s} giây. |
| Session expired | Phiên đăng nhập đã hết hạn. Vui lòng đăng nhập lại. |
| No permission (403) | Bạn không có quyền thực hiện thao tác này. |
| Login failed | Email hoặc mật khẩu không đúng. |
| Account locked | Đăng nhập sai quá nhiều lần. Vui lòng thử lại sau {m} phút. |
| Upload too large | Ảnh vượt quá 5 MB. Vui lòng chọn ảnh nhỏ hơn. |
| Upload wrong type | Chỉ hỗ trợ ảnh JPG, PNG hoặc WebP. |
| Content hidden (410) | Nội dung này không còn khả dụng. |
| Not found (404) | Không tìm thấy trang bạn cần. |

## 6. State matrix (every data section)

| State | Shows | Rule |
|---|---|---|
| Loading | Skeleton matching final layout | No spinners on content pages; spinner allowed inside buttons |
| Content | Data | — |
| Empty | EmptyState (§4) | Always offers a next step where possible |
| Error | ErrorState with Thử lại | Section-level; the rest of the page keeps working |
| Partial / stale | Last good data + small "Đang cập nhật…" | ISR pages and optimistic updates |
| Offline | Toast "Mất kết nối" + retry | Reader keeps working on the loaded chapter |
| No permission | Hidden action (CapabilityGate) or 403 page | Never show a button that will always fail |

## 7. Accessibility checklist (per screen, checked at PASS)

- [ ] Contrast AA for all text and UI parts in every theme
- [ ] Every interactive element keyboard-reachable with a visible focus ring, logical tab order
- [ ] Touch targets ≥ 44×44px
- [ ] Icon-only buttons have Vietnamese `aria-label`
- [ ] Form fields have visible labels; errors linked via `aria-describedby`
- [ ] Headings in order (one `h1` per page)
- [ ] `lang="vi"` on `<html>`
- [ ] Reduced motion respected
- [ ] Usable at 200% zoom and at 320px width
- [ ] Color never the only signal (status, rating, errors)
