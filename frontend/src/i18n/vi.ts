/** Vietnamese text for every error code the website can receive (INTEGRATION §8.2). */
export const errorMessages: Record<string, string> = {
  "catalog.story_not_found": "Không tìm thấy truyện này.",
  "catalog.chapter_not_found": "Không tìm thấy chương này.",
  "catalog.bad_slug": "Địa chỉ truyện không hợp lệ.",
  "catalog.bad_chapter_number": "Số chương không hợp lệ.",
  "stats.bad_beacon": "Dữ liệu lượt đọc không hợp lệ.",
  "stats.bad_origin": "Yêu cầu không đến từ trang web này.",
  "server.not_built": "Chức năng này chưa sẵn sàng.",
  "server.not_ready": "Hệ thống đang khởi động. Vui lòng thử lại sau ít phút.",
  "server.timeout": "Máy chủ phản hồi quá lâu. Vui lòng thử lại.",
  "server.body_too_large": "Nội dung gửi lên quá lớn.",
  "server.not_found": "Không tìm thấy nội dung bạn yêu cầu.",
  "internal.error": "Hệ thống gặp lỗi. Vui lòng thử lại sau.",
  "network.unavailable": "Không kết nối được máy chủ. Vui lòng kiểm tra mạng và thử lại.",
};

/**
 * Codes above that `vocuc error-codes --json` does not list, because no backend module
 * declares them. `pnpm check:contracts` rejects any other code the backend does not know.
 */
export const codesOutsideRegistry: readonly string[] = [
  "stats.bad_beacon",
  "stats.bad_origin",
  "server.not_built",
  "server.not_ready",
  "server.timeout",
  "server.body_too_large",
  "server.not_found",
  "internal.error",
  "network.unavailable",
];
