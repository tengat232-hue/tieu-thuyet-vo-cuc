# Security Design

Status: DRAFT for owner approval. Threats, controls and rules for v2. Related decisions: ADR-006 (sessions), ADR-008 (structured content), ADR-016 (abuse), ADR-019 (capabilities), ADR-024 (2FA). Host-level isolation is in DEPLOYMENT.md §8.

## 1. Threats

| # | Threat | Main controls |
|---|---|---|
| T1 | Bulk scraping of the catalog | §3: edge limits and bot filtering, no bulk endpoints, one chapter per request |
| T2 | Spam and abusive content | verified email to write, new-account limits, Turnstile, reports + moderation queue, kill-switch flags |
| T3 | Account takeover (credential stuffing, brute force, session theft) | Argon2id, throttling and lockout, Turnstile, HttpOnly `__Host-` cookies, 2FA for staff |
| T4 | Privilege abuse (staff overreach, author touching others' stories) | capabilities + ownership checks, 2FA + re-auth, append-only audit log |
| T5 | Injection and XSS | SQLx parameterized queries, structured chapter content, plain-text comments, React escaping, CSP |
| T6 | CSRF | SameSite cookies + double-submit token + Origin check |
| T7 | Malicious uploads | size/type checks, content sniffing, re-encoding, metadata stripping, quotas |
| T8 | Denial of service on a small VPS | Cloudflare, nginx limits, in-process limits, timeouts, body limits, bounded concurrency |
| T9 | Data loss | encrypted off-site backups, WAL archiving, restore drills (DEPLOYMENT.md §11) |
| T10 | Secret leakage and neighbour risk on a shared host | env file 600, no secrets in repo/logs, least-privilege DB roles (DEPLOYMENT.md §8) |
| T11 | Personal data misuse | data minimization, deletion/anonymization, privacy policy (§8) |

## 2. Authentication and sessions

- Passwords: Argon2id (BACKEND §4), common-password blocklist, no composition rules, no forced rotation.
- Sessions: opaque 256-bit token in `__Host-vc_session` (HttpOnly, Secure, SameSite=Lax, Path=/), only its hash stored; 30 days idle / 90 days absolute; token rotated at login and on privilege change; all sessions revoked on password change, reset, ban.
- 2FA: TOTP mandatory for staff/admin capabilities, optional for others; sensitive admin actions need a 2FA code of the last 10 minutes. A password never counts as a second factor (#300).
- Account enumeration: login and reset responses do not reveal whether an email exists; registration reports "email already used" only after Turnstile passes, whatever the flag `captcha` says (it is about the login only).
- An address is confirmed only together with a session or the password of the account, or by a new password set through the mail (#301).
- Email verification required to write (comments, ratings, reports, publishing).

## 3. Abuse and scraping

| Layer | Control |
|---|---|
| Cloudflare (production) | DDoS absorption, Bot Fight Mode, one rate-limiting rule on page bursts, cache in front of everything public |
| nginx | project-specific per-IP limit zones using the real client IP (DEPLOYMENT.md §3.2); generous for pages because of mobile carrier NAT; origin lock to Cloudflare in production |
| API | per-IP and per-account classes (API.md §1); stricter for accounts younger than 24 h |
| Product design | max page size 50, cursor pagination only, no export endpoints, chapter list returns metadata only, chapter text one chapter per request |
| Behavioural | sequential chapter fetching at machine speed across many stories → progressive slowdown, then temporary block (edge rules; logged for staff) |
| Crawlers | Googlebot/Bingbot verified by reverse DNS are exempt from scrape limits |
| Kill switches | feature flags close registration, comments or uploads instantly |
| Copying | text selection stays allowed (anti-copy scripts hurt readers and do not stop scrapers) |

## 4. CSRF and browser security

- CSRF: double-submit token (`__Host-vc_csrf` cookie + `X-CSRF-Token` header) on all unsafe methods, plus `Origin` must equal `VOCUC_PUBLIC_ORIGIN`. GET never changes state.
- Headers (set by nginx): `Strict-Transport-Security: max-age=31536000; includeSubDomains`, `X-Content-Type-Options: nosniff`, `Referrer-Policy: strict-origin-when-cross-origin`, `Permissions-Policy` (camera, mic, geolocation off), `X-Frame-Options: DENY`.
- **CSP of public pages**: `default-src 'self'; img-src 'self' data:; script-src 'self' 'unsafe-inline' https://challenges.cloudflare.com; frame-src https://challenges.cloudflare.com; style-src 'self' 'unsafe-inline'; object-src 'none'; base-uri 'self'; form-action 'self'; frame-ancestors 'none'`.
  Trade-off, stated honestly: nonce-based CSP would be stronger but makes ISR pages uncacheable (every response would differ). Because chapter text and comments can never contain HTML (ADR-008) and React escapes all text, the XSS surface is small; `'unsafe-inline'` scripts are accepted for v1 and revisited if Next.js static-page hashing becomes practical.
  **Protected pages** (Studio, staff, admin, account) are never cached and get a nonce per request in Release 1 (OP-03, #307).

## 5. Authorization

- Every endpoint declares its access level, rate class, body limit, cache policy and audit need (API.md). A module that adds an endpoint without all five fails review.
- Capability checks happen in the backend extractor; ownership checks happen in the use case (so they cannot be skipped by a new route).
- Staff and admin writes always write `audit_log` with before/after values, reason, request ID and IP prefix. The database role cannot update or delete audit rows.
- Guards: no self role changes, no self-sanction, no removing the last owner, owner role not editable in the UI.

## 6. Content and uploads

- Chapter text: block documents validated against the schema; unknown block types or marks rejected; text length limits.
- Comments: plain text, URLs shown as text (not links) for accounts younger than 7 days.
- Uploads (full design: [MEDIA.md](MEDIA.md) §4–5): direct to storage through presigned URLs that bind size and SHA-256; magic-byte sniffing (JPEG/PNG/WebP images; ZIP containers for DOCX/EPUB); header-only dimension limits before decoding; zip-bomb limits (ratio ≤ 100, ≤ 100 MB, no `..`); archives (CBZ) unpacked only in the browser; re-encoded to WebP with all metadata removed; only variants are served, from a separate cookieless origin; originals kept private; byte quotas per author.
- Media is served from `/media/` with `Content-Type` fixed by extension and `Content-Disposition: inline`; never executable paths.

## 7. Secrets and operations

- Secrets only in the deploy user's `~/vocuc/{test,prod}/.env` (mode 600, directory mode 700) and GitHub Actions secrets for CI; `deploy/env.example` documents names only.
- Logs never contain passwords, tokens, cookies, emails in full or request bodies.
- Dependencies: `cargo audit` and `pnpm audit` in CI; Dependabot weekly; container images rebuilt monthly for base-image security updates.
- Backups encrypted before leaving the host (DEPLOYMENT.md §11).

## 8. Privacy (Vietnamese personal data rules)

Vietnam regulates personal data processing: Law 91/2025/QH15 and, since 2026-01-01, Decree 356/2025/ND-CP in place of Decree 13/2023 (from summaries; a lawyer confirms the legal text before launch). A leak: `docs/RUNBOOK.md` §9. Design measures:
- Collect only what is needed: email, handle, password hash; no phone numbers or real names in Release 1. Phone verification required by Decree 147/2024 is **deferred by the owner** until the project becomes a company; its design (encrypted numbers, anti-SMS-pumping limits) is kept in ADR-036.
- Privacy policy and terms in Vietnamese, explicit consent at registration.
- Users can export their own data (profile, comments, ratings, library) and delete their account (DOMAIN §3.1).
- IP addresses stored only as prefixes (/24, /48) for abuse handling; raw IPs only in short-lived nginx logs (rotated, 14 days).
- Personal data stays on the VPS and the backup storage; any new processor (email provider, CDN) is listed in the privacy policy.

## 8a. Copyright takedown (REQUIREMENTS §6)

Public form `POST /takedown-requests` (Captcha, auth-class rate limit) → moderation case `copyright` at high priority. Admin `takedown` hides the content with a legal reason (not deleted, so it can be restored after a valid counter-notice), notifies the author and writes an audit entry. Claimant contact data is personal data: kept for 2 years after the case closes, then deleted.

## 9. Security roadmap

| When | Items |
|---|---|
| v1 (built in) | everything above |
| After launch | Cloudflare paid WAF rules if abuse appears, anomaly alerts (traffic, errors, mass reports), content fingerprinting for re-uploaded stolen chapters |
| Later | device management UI, risk-based login challenges, bug-bounty/disclosure policy, watermarking paid chapters (with monetization) |
