/** Vietnamese text for every error code the website can receive (INTEGRATION §8.2).
 * One file per module in `errors/` (PL-01); later modules fill only their own file.
 * Node also reads this file directly (`pnpm check:contracts`), so the imports
 * keep their `.ts` ending.
 */
import { governanceErrors } from "./errors/governance.ts";
import { identityErrors } from "./errors/identity.ts";
import { mediaErrors } from "./errors/media.ts";
import { catalogErrors } from "./errors/catalog.ts";
import { libraryErrors } from "./errors/library.ts";
import { communityErrors } from "./errors/community.ts";
import { statsErrors } from "./errors/stats.ts";
import { discoveryErrors } from "./errors/discovery.ts";
import { notifyErrors } from "./errors/notify.ts";
import { moderationErrors } from "./errors/moderation.ts";
import { consoleErrors } from "./errors/console.ts";
import { platformErrors } from "./errors/platform.ts";

export const errorMessages: Record<string, string> = {
  ...governanceErrors,
  ...identityErrors,
  ...mediaErrors,
  ...catalogErrors,
  ...libraryErrors,
  ...communityErrors,
  ...statsErrors,
  ...discoveryErrors,
  ...notifyErrors,
  ...moderationErrors,
  ...consoleErrors,
  ...platformErrors,
};

/**
 * Codes above that `vocuc error-codes --json` does not list, because no backend module
 * declares them. `pnpm check:contracts` rejects any other code the backend does not know.
 */
export const codesOutsideRegistry: readonly string[] = [
  "stats.bad_beacon",
  "stats.bad_origin",
  "server.not_ready",
  "server.timeout",
  "server.body_too_large",
  "server.not_found",
  "internal.error",
  "network.unavailable",
  "server.busy",
  "request.rate_limited",
  "request.idempotency_mismatch",
  "request.idempotency_key_invalid",
  "request.precondition_required",
  "request.version_conflict",
  "auth.required",
  "auth.forbidden",
  "auth.verify_email",
  "auth.mfa_required",
  "auth.csrf",
];
