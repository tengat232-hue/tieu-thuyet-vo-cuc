# Tiểu Thuyết Vô Cực v2 — Quy trình làm việc

> Tài liệu này là **luật chơi** cho mọi AI agent tham gia dự án. Chưa có dòng code nào được viết cho đến khi chủ dự án duyệt tài liệu này và nói rõ "bắt đầu".
> Bối cảnh đã chốt: tái sử dụng backend Rust đã viết; frontend thiết kế lại trong Figma trước (vàng – trắng – xanh biển, điện thoại + laptop); miễn phí hoàn toàn, kiếm tiền sau; 4 vai trò: độc giả, tác giả, nhân viên, admin.
> **Mục tiêu hạ tầng:** chạy trên Oracle VPS ARM 3 core / 12GB RAM / 100GB disk, phục vụ 1.000 người dùng đồng thời. Mọi quyết định kiến trúc phải vừa trong ngân sách này: ưu tiên cache (Redis, HTTP cache, CDN cho bìa/static), truy vấn DB có index + connection pool, SSR có cache, ảnh bìa nén + resize, giới hạn tài nguyên từng container trong Docker Compose.

---

## 1. Nguyên tắc bất biến

1. **Thiết kế trước, code sau.** Mọi màn hình phải có bản Figma được duyệt trước khi code. Code bám theo Figma, không tự chế giao diện.
2. **Cổng duyệt của chủ dự án.** Các mốc sau bắt buộc dừng chờ duyệt: (a) quy trình này, (b) thiết kế Figma từng nhóm màn hình, (c) danh sách module, (d) bắt đầu code, (e) merge vào nhánh chính, (f) deploy. Không có duyệt = không làm bước tiếp theo.
3. **Module siêu nhỏ.** Mỗi nhiệm vụ giao cho agent là **một** đơn vị nhỏ nhất có thể kiểm chứng độc lập: một hàm, một API endpoint, một component, một trang con. Nếu không mô tả được tiêu chí pass trong 5 dòng thì module còn quá to — chia nhỏ tiếp.
4. **Không pass test = chưa xong.** Không có ngoại lệ "code xong rồi test sau". Module chỉ được đánh dấu hoàn thành khi toàn bộ test của nó xanh và đã ghi báo cáo.
5. **Báo cáo bằng file .md.** Mọi kết quả nằm trong file, không nằm trong trí nhớ của agent. Agent sau đọc file là biết trạng thái thật.
6. **Không tự mở rộng phạm vi.** Agent chỉ làm đúng module được giao. Thấy vấn đề ngoài phạm vi thì ghi vào báo cáo mục "Phát hiện ngoài phạm vi", không tự sửa.
7. **Tiết kiệm token.** Báo cáo ngắn, đúng trọng tâm. Không gửi nội dung không được yêu cầu. Không lặp lại việc đã pass.
8. **Ngôn ngữ.** Trao đổi, code, comment, commit, báo cáo: tiếng Anh. Giao diện và nội dung trang web: tiếng Việt.

---

## 2. Các giai đoạn

### Giai đoạn 0 — Kiểm kê backend Rust hiện có
- Liệt kê toàn bộ crate, endpoint, bảng dữ liệu, test hiện có (40 smoke test).
- Đối chiếu với nhu cầu v2 (4 vai trò, nhân viên + phân quyền, kiểm duyệt, nhật ký thao tác).
- Kết quả: báo cáo `reports/00-kiem-ke-backend.md` gồm: giữ nguyên gì, sửa gì, viết thêm gì, bỏ gì.
- **Cổng duyệt:** chủ dự án duyệt danh sách giữ/sửa/thêm/bỏ.

### Giai đoạn 1 — Chốt thiết kế Figma
- Thiết kế đủ các nhóm màn hình: độc giả (trang chủ, thể loại, chi tiết truyện, trang đọc, tủ sách, hồ sơ), tác giả (Author Studio), nhân viên (hàng đợi kiểm duyệt), admin (dashboard, phân quyền).
- Mỗi màn hình có bản laptop + điện thoại.
- Trích xuất design token từ Figma: màu, font, khoảng cách, bo góc, bóng đổ → `reports/01-design-tokens.md`.
- **Cổng duyệt:** từng nhóm màn hình.

### Giai đoạn 2 — Kiến trúc frontend & hợp đồng API
- Chốt stack frontend (đề xuất Next.js), cấu trúc thư mục, cách gọi API, quản lý trạng thái, xác thực.
- Lập bảng đối chiếu: mỗi màn hình cần endpoint nào; endpoint thiếu thì thành module backend riêng.
- **Cổng duyệt:** kiến trúc + bảng đối chiếu.

### Giai đoạn 3 — Chia module
- Toàn bộ công việc chia thành danh sách module siêu nhỏ, mỗi module có mã số (ví dụ `FE-014`, `BE-007`), phụ thuộc lẫn nhau được ghi rõ, thứ tự thực hiện theo phụ thuộc.
- Danh sách nằm ở `MODULES.md`, là nguồn sự thật duy nhất về trạng thái.
- **Cổng duyệt:** danh sách module.

### Giai đoạn 4 — Vòng lặp thực thi từng module
Mỗi module chạy đúng vòng lặp ở mục 4. Nhiều module độc lập có thể chạy song song bởi nhiều agent, nhưng mỗi module một agent chịu trách nhiệm đến cùng.

### Giai đoạn 5 — Tích hợp & kiểm thử tổng
- Ghép các module, chạy kiểm thử đầu-cuối các luồng chính: đăng ký → đọc truyện → bình luận; tác giả đăng chương → nhân viên duyệt → hiển thị; admin phân quyền → nhân viên bị giới hạn đúng quyền.
- Kiểm tra hiệu năng, bảo mật cơ bản, đối chiếu giao diện với Figma.
- **Cổng duyệt:** kết quả kiểm thử tổng.

### Giai đoạn 6 — Deploy
- Docker Compose, cấu hình 100% qua biến môi trường, HTTPS, backup.
- **Cổng duyệt:** trước khi deploy và sau khi kiểm tra bản chạy thật.

---

## 3. Định nghĩa một module

Một module hợp lệ phải thỏa **tất cả** các điều sau:

| Tiêu chí | Giới hạn |
|---|---|
| Phạm vi | 1 hàm / 1 endpoint / 1 component / 1 trang con |
| File chạm vào | Tối đa 3 file (không tính file test) |
| Đầu vào – đầu ra | Mô tả được bằng văn bản ngắn, không mơ hồ |
| Kiểm chứng | Có test tự động chạy được, kết quả rõ ràng pass/fail |
| Phụ thuộc | Chỉ phụ thuộc module đã pass |
| Thời lượng | Một agent làm xong trong một phiên làm việc |

Ví dụ module đúng cỡ:
- `BE-012` — Endpoint `GET /api/v1/stories/{id}/chapters` trả danh sách chương phân trang.
- `FE-021` — Component `CoverCard` hiển thị bìa, tên, tác giả, điểm đánh giá theo đúng Figma.
- `FE-034` — Hàm `formatViews(128400)` trả `"128K"`.

Ví dụ module quá to (phải chia): "Làm trang chủ", "Làm hệ thống auth", "Làm dashboard admin".

---

## 4. Vòng lặp bắt buộc cho mỗi module

```
1. NHẬN SPEC      → Đọc spec module trong MODULES.md + thiết kế Figma liên quan
2. VIẾT TEST      → Viết test trước, chạy để xác nhận test đỏ (chưa có code)
3. CODE TỐI THIỂU → Chỉ code đủ để test xanh, không thêm tính năng ngoài spec
4. CHẠY TEST      → Toàn bộ test của module + test hồi quy của module liên quan
5. TỰ RÀ SOÁT     → Đối chiếu spec, Figma, quy tắc code; sửa nếu lệch
6. BÁO CÁO        → Ghi reports/<mã-module>.md theo mẫu ở mục 6
7. CẬP NHẬT       → Đổi trạng thái module trong MODULES.md thành PASS
8. DỪNG           → Không tự lấy module tiếp theo khi chưa được giao
```

Quy tắc khi test fail:
- Sửa code, không sửa test để cho qua — trừ khi spec sai, khi đó dừng lại và báo cáo để chủ dự án quyết.
- Fail quá 3 vòng sửa mà không rõ nguyên nhân: dừng, ghi báo cáo trạng thái FAIL kèm phân tích, chờ chỉ đạo. Không đoán mò sửa tiếp.
- Module FAIL không được merge, không module nào được phụ thuộc vào nó.

---

## 5. Chiến lược test theo tầng

| Tầng | Công cụ đề xuất | Bắt buộc cho |
|---|---|---|
| Unit test backend | `cargo test` | Mọi hàm logic, validation, phân quyền |
| Test API / hợp đồng | Smoke test HTTP trên DB thật (như bộ 40 test cũ) | Mọi endpoint: đúng mã trạng thái, đúng cấu trúc JSON, đúng quyền theo vai trò |
| Unit test frontend | Vitest | Hàm tiện ích, logic trạng thái |
| Test component | Vitest + Testing Library | Component hiển thị đúng dữ liệu, đúng trạng thái rỗng/lỗi/tải |
| Đối chiếu Figma | Ảnh chụp màn hình so với frame Figma | Mọi màn hình, cả laptop lẫn điện thoại |
| Kiểm thử đầu-cuối | Playwright | Luồng chính của 4 vai trò (giai đoạn 5) |
| Hiệu năng | Đo thời gian tải trang đọc, trang chủ | Mốc giai đoạn 5 |
| Bảo mật | Rà soát phân quyền, đầu vào, token | Mọi endpoint ghi dữ liệu |

Nguyên tắc test:
- Mỗi module tối thiểu có: 1 test đường đúng (happy path), 1 test biên (dữ liệu rỗng/giới hạn), 1 test lỗi (sai quyền/không tồn tại) nếu áp dụng được.
- Test phải chạy lại được bằng một lệnh duy nhất, ghi rõ lệnh đó trong báo cáo.
- Không mock thứ có thể test thật (đặc biệt là database và phân quyền).

---

## 6. Báo cáo và theo dõi trạng thái

### `MODULES.md` — bảng trạng thái tổng
| Mã | Module | Phụ thuộc | Trạng thái | Báo cáo |
|---|---|---|---|---|
| BE-001 | … | — | CHƯA LÀM / ĐANG LÀM / PASS / FAIL | reports/BE-001.md |

### `reports/<mã-module>.md` — mẫu báo cáo bắt buộc
```markdown
# <Mã> — <Tên module>
- Trạng thái: PASS / FAIL
- Agent thực hiện: <tên>
- Ngày: <yyyy-mm-dd>

## Đã làm gì
- (gạch đầu dòng ngắn, đúng phạm vi spec)

## Test đã chạy
| Lệnh | Kết quả | Ghi chú |
|---|---|---|
| cargo test ... | 12/12 pass | |

## Bằng chứng
- (kết quả test, ảnh chụp đối chiếu Figma nếu là giao diện)

## Phát hiện ngoài phạm vi
- (vấn đề thấy được nhưng không tự sửa; để trống nếu không có)

## Rủi ro còn lại
- (điều chưa chắc chắn; để trống nếu không có)
```

Quy tắc báo cáo:
- Báo cáo viết **sau khi** test chạy xong, số liệu lấy từ kết quả thật, không ước lượng.
- Trạng thái trong `MODULES.md` chỉ đổi thành PASS khi file báo cáo đã tồn tại.
- Báo cáo sai sự thật (chưa test mà ghi pass) là lỗi nghiêm trọng nhất của agent.

---

## 7. Quy tắc Git / GitHub

- Mỗi module một nhánh: `module/<mã>-<tên-ngắn>` (ví dụ `module/fe-021-cover-card`).
- Commit chỉ chứa thay đổi của module đó + test + báo cáo.
- Thông điệp commit: `<mã>: <mô tả ngắn>` (ví dụ `FE-021: CoverCard theo Figma`).
- Chỉ merge vào nhánh chính khi: test xanh, báo cáo đã ghi, và qua cổng duyệt merge.
- Không commit secret, không hardcode domain/IP/key — cấu hình qua biến môi trường.

---

## 8. Vai trò và trách nhiệm

| Vai trò | Trách nhiệm |
|---|---|
| Chủ dự án | Duyệt các cổng, chốt quyết định sản phẩm/thiết kế, quyết khi spec mâu thuẫn |
| Agent điều phối (Muse) | Chia module, giao việc dạng đích đến + ràng buộc, kiểm tra báo cáo, tổng hợp trạng thái, không tự code thay khi đã giao |
| Agent thực thi | Nhận một module, chạy đúng vòng lặp mục 4, báo cáo trung thực, dừng đúng lúc |

Cách giao việc cho agent thực thi (không mớm giải pháp):
> **Đích đến:** module cần đạt được gì. **Vấn đề:** khó khăn kiến trúc/kỹ thuật cần giải quyết. **Ràng buộc không thương lượng:** spec, Figma, test bắt buộc, phạm vi file. Agent tự suy luận cách làm.

---

## 9. Việc tiếp theo (chờ duyệt)

1. Chủ dự án duyệt/chỉnh tài liệu quy trình này.
2. Giai đoạn 0: kiểm kê backend Rust → báo cáo giữ/sửa/thêm/bỏ.
3. Giai đoạn 1: thiết kế tiếp các màn hình Figma còn lại (chi tiết truyện, trang đọc, Author Studio, kiểm duyệt, dashboard admin).
4. Sau khi 0 và 1 xong mới chia module và xin duyệt bắt đầu code.
