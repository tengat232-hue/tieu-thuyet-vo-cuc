import { expect, it } from "vitest";
import { codesOutsideRegistry } from "./vi";

it("codesOutsideRegistry contains each code PL-02 adds", () => {
  for (const code of [
    "server.busy",
    "request.rate_limited",
    "request.idempotency_mismatch",
    "request.idempotency_key_invalid",
    "request.precondition_required",
    "request.version_conflict",
    "auth.verify_email",
    "auth.csrf",
  ]) {
    expect(codesOutsideRegistry).toContain(code);
  }
});
