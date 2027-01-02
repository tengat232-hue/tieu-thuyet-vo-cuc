import { errorMessages } from "../../i18n/vi";

export type ApiError = {
  /** Stable code from the error envelope, or `internal.error` / `network.unavailable`. */
  code: string;
  /** Vietnamese text for the reader. */
  message: string;
  requestId?: string;
  /** HTTP status; 0 when no response arrived. */
  status: number;
  /** Reason for each wrong field. */
  fields?: Record<string, string>;
  details?: unknown;
  /** Seconds, from the header. */
  retryAfter?: number;
};

export type ApiResult<T> = { ok: true; data: T; etag?: string } | { ok: false; error: ApiError };

export function errorText(code: string, requestId?: string): string {
  // hasOwn: a code such as "constructor" must not find Object.prototype.
  if (Object.hasOwn(errorMessages, code)) return errorMessages[code];
  return `Đã có lỗi xảy ra. Mã yêu cầu: ${requestId ?? "không rõ"}`;
}

/** An error of the API as an exception. */
export class ApiFailure extends Error {
  readonly error: ApiError;

  constructor(error: ApiError) {
    super(error.message);
    this.name = "ApiFailure";
    this.error = error;
  }
}

export function unwrap<T>(result: ApiResult<T>): T {
  if (result.ok) return result.data;
  throw new ApiFailure(result.error);
}

/** Whatever was thrown, as an error that can be shown. */
export function toApiError(reason: unknown): ApiError {
  if (reason instanceof ApiFailure) return reason.error;
  return { code: "internal.error", message: errorText("internal.error"), status: 0 };
}

const reasons: Record<string, string> = {
  required: "Hãy nhập mục này.",
  too_short: "Nội dung quá ngắn.",
  too_long: "Nội dung quá dài.",
  too_small: "Giá trị quá nhỏ.",
  too_large: "Giá trị quá lớn.",
  too_many: "Có quá nhiều mục.",
  duplicate: "Giá trị này đã có.",
  not_allowed: "Giá trị này không được phép.",
  invalid: "Giá trị chưa đúng",
};

export function fieldText(reason: string): string {
  return Object.hasOwn(reasons, reason) ? reasons[reason] : "Giá trị chưa đúng";
}
