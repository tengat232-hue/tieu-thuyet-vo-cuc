import { errorMessages } from "../../i18n/vi";

export type ApiError = {
  code: string;
  message: string;
  requestId?: string;
  status: number;
};

export type ApiResult<T> = { ok: true; data: T } | { ok: false; error: ApiError };

export function errorText(code: string, requestId?: string): string {
  const mapped = errorMessages[code];
  if (mapped) {
    return mapped;
  }
  return `Đã có lỗi xảy ra. Mã yêu cầu: ${requestId ?? "không rõ"}`;
}
