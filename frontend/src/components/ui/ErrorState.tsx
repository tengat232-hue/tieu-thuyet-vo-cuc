"use client";

import { Button } from "./Button";

export function ErrorState({
  message,
  requestId,
  onRetry,
}: {
  message: string;
  requestId?: string;
  onRetry?: () => void;
}) {
  return (
    <div className="ui-state ui-state-error" role="alert">
      <h3>{message}</h3>
      {requestId ? (
        <p className="ui-request-id">Mã yêu cầu: {requestId}</p>
      ) : null}
      {onRetry ? (
        <Button variant="secondary" onClick={onRetry}>
          Thử lại
        </Button>
      ) : null}
    </div>
  );
}
