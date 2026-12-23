import { errorMessages } from "../../i18n/vi";

export type ApiError = {
  /** Stable code from the error envelope, or `internal.error` / `network.unavailable`. */
  code: string;
  /** Vietnamese text for the reader. */
  message: string;
  requestId?: string;
  /** HTTP status; 0 when no response arrived. */
  status: number;
};

export type ApiResult<T> = { ok: true; data: T } | { ok: false; error: ApiError };

export function errorText(code: string, requestId?: string): string {
  // hasOwn: a code such as "constructor" must not find Object.prototype.
  if (Object.hasOwn(errorMessages, code)) return errorMessages[code];
  return `Đã có lỗi xảy ra. Mã yêu cầu: ${requestId ?? "không rõ"}`;
}
