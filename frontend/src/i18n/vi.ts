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
 * Every non-catalog code above, declared by a backend module or not (CN-01 added the
 * governance, auth and media codes when those modules started declaring them).
 * `pnpm check:contracts` rejects any code the backend does not know that is not listed.
 */
export const codesOutsideRegistry: readonly string[] = [
  "governance.setting_not_found",
  "governance.flag_not_found",
  "governance.bad_setting",
  "governance.bad_announcement",
  "auth.required",
  "auth.forbidden",
  "auth.bad_credentials",
  "auth.suspended",
  "auth.banned",
  "auth.captcha_required",
  "auth.busy",
  "auth.invalid_credentials",
  "auth.email_taken",
  "auth.handle_taken",
  "auth.handle_invalid",
  "auth.email_invalid",
  "auth.password_weak",
  "auth.password_required",
  "auth.mfa_required",
  "auth.mfa_invalid",
  "auth.mfa_locked",
  "auth.token_invalid",
  "auth.token_expired",
  "auth.captcha_failed",
  "auth.account_suspended",
  "auth.account_banned",
  "auth.account_deleted",
  "auth.email_not_verified",
  "auth.registration_closed",
  "auth.user_not_found",
  "auth.role_not_found",
  "auth.owner_protected",
  "auth.sanction_invalid",
  "media.not_found",
  "media.blocked",
  "media.not_ready",
  "media.too_large",
  "media.bad_type",
  "media.upload_invalid",
  "media.purpose_invalid",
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
