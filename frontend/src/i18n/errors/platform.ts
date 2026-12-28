/** Vietnamese text for the error codes of the platform module (PL-01, PL-02). */
export const platformErrors: Record<string, string> = {
  "server.not_ready": "Hệ thống đang khởi động. Vui lòng thử lại sau ít phút.",
  "server.timeout": "Máy chủ phản hồi quá lâu. Vui lòng thử lại.",
  "server.body_too_large": "Nội dung gửi lên quá lớn.",
  "server.not_found": "Không tìm thấy nội dung bạn yêu cầu.",
  "internal.error": "Hệ thống gặp lỗi. Vui lòng thử lại sau.",
  "network.unavailable": "Không kết nối được máy chủ. Vui lòng kiểm tra mạng và thử lại.",
  "server.busy": "Hệ thống đang bận. Vui lòng thử lại sau vài giây.",
  "request.rate_limited": "Bạn thao tác quá nhanh. Vui lòng chờ một lát rồi thử lại.",
  "request.idempotency_mismatch": "Yêu cầu này đã được gửi với nội dung khác. Vui lòng tải lại trang và thử lại.",
  "request.idempotency_key_invalid": "Yêu cầu không hợp lệ. Vui lòng tải lại trang và thử lại.",
  "request.precondition_required": "Thiếu phiên bản của nội dung. Vui lòng tải lại trang và thử lại.",
  "request.version_conflict": "Nội dung đã được thay đổi ở nơi khác. Vui lòng tải lại trang để xem bản mới nhất.",
  "auth.verify_email": "Bạn cần xác nhận địa chỉ email để tiếp tục.",
  "auth.csrf": "Phiên làm việc không còn hợp lệ. Vui lòng tải lại trang và thử lại.",
  "media.storage_full": "Kho lưu tệp đang đầy nên chưa thể tải lên. Vui lòng thử lại sau.",
};
