# Backend — "Tiểu Thuyết Vô Cực"

Rust workspace (`edition 2021`): `common`, `domain`, `ports`, `adapters`, `app`, `api`.
One-way dependencies: `api → app → domain`, `app → ports ← adapters`.

## Chạy local

```bash
# 1. Postgres đang chạy (docker compose ở repo root), rồi:
cp ../../.env.example ../../.env   # điền DATABASE_URL, JWT_*_SECRET...

# 2. Build & chạy (migration tự chạy lúc khởi động)
cargo run -p ttvc-api

# 3. Kiểm tra
curl localhost:8080/api/v1/health
# OpenAPI + Swagger UI: http://localhost:8080/api-docs
```

Biến môi trường bắt buộc: `DATABASE_URL`, `JWT_ACCESS_SECRET`, `JWT_REFRESH_SECRET`.
Còn lại có default — xem `.env.example` ở repo root.

Tài khoản đầu tiên đăng ký sẽ tự thành **admin** (để bootstrap hệ thống).

## Trạng thái implement

**Đã xong:**
- Auth: register / login / refresh (rotation, httpOnly cookie) / logout / me — Argon2, JWT HS256 ép cứng
- Stories: tạo (author+), xem (chỉ `approved` public; draft/pending → 404 với người lạ), sửa (chủ), gửi duyệt (AI pre-screen stub → `pending`)
- Chapters: thêm chương (chủ), danh sách, đọc full + ghi view dedupe theo IP hash
- Taxonomy: cây thể loại 2 cấp + `story_count`, chi tiết thể loại, tag phổ biến, tác giả tự gắn nhãn tùy ý (auto-tạo, tối đa 10), gỡ nhãn
- Comments: bình luận cấp truyện + theo đoạn văn, ẩn bình luận (chủ comment / chủ truyện / mod+)
- Like (409 khi trùng), rating 1–5 (upsert), favorite theo collection
- Rankings: top views, top ratings (lọc `rating_count >= 10`)
- Studio: truyện của mình, stats (views/likes/comments + views theo ngày)
- Admin: reports (mod+), resolve (ban_user chỉ admin), users, đổi role, ban — guards: không tự ban/tự hạ quyền, không để 0 admin; mọi hành động ghi audit log
- Bảo mật: error envelope `{error:{code,message,request_id}}`, `X-Request-ID`, rate limit/IP, CORS allowlist từ env, ownership check ở service layer
- Migrations SQL + seed 29 thể loại tiếng Việt; Dockerfile multi-stage (stage `runtime`)

**TODO:**
- `adapters::sqlite` — mới là stub, hiện chỉ dùng `DB_DIALECT=postgres`
- `POST /uploads` — trả 501, chờ pipeline upload (doc 06)
- AI gateway thật — hiện là stub log + "pending human review" (đổi provider bằng `AI_PROVIDER`/`AI_BASE_URL`/`AI_API_KEY`)
- Storage (S3/R2/OCI) và cache (Redis) — mới là stub/noop
- WebSocket realtime, nhắn tin, password reset, votes, 2FA
- Cursor pagination (hiện dùng limit/offset)
