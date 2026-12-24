# IC-5 — Checkpoint: accounts

- Layer: e2e
- Depends on: ID-04, ID-05, ID-06, ID-07, ID-08, ID-10, ID-11, ID-12, UI-15, UI-16, UI-17, UI-19, UI-31, UI-32, GV-02, GV-03, MO-05, OP-01, OP-02, OP-07
- Status: draft (the owner approves it by merging the Release 1 spec set)
- Size check: one folder or file

## Goal
Register, confirm, log in, reset, 2FA, leave.

## Context pack (the ONLY things the agent reads besides this spec)
- `docs/INTEGRATION.md` §9
- `docs/ROADMAP.md` §3.3

## Interfaces you can use
**ID-04** — Register and confirm the e-mail address: Handlers of the part `register`, job `identity.email_send`.

**ID-05** — Login, logout, CSRF cookie: Handlers of the part `login`.

**ID-06** — Forgotten and changed passwords: Handlers of the part `reset`.

**ID-07** — Two-factor authentication: Handlers of the part `mfa`: setup, enable, login step, re-check, disable.

**ID-08** — My account: read and change: Handlers of the part `me`.

**ID-10** — Admin: find users, give roles: Handlers of the part `admin_users`.

**ID-11** — Delete an account: Handler and jobs of the part `deletion`, event `identity.user_deleted.v1`.

**ID-12** — Create the owner on the command line: `vocuc admin bootstrap --email <e>` and `vocuc admin reset-2fa --email <e>`.

**UI-15** — Register, log in, confirm: Routes `/dang-ky`, `/dang-nhap` (with the 2FA step), `/xac-minh-email`.

**UI-16** — New password; account page: Routes `/quen-mat-khau`, `/dat-lai-mat-khau`, `/tai-khoan` (profile, password, "Trở thành tác giả").

**UI-17** — Two-factor setup; delete account: Pages `/tai-khoan/bao-mat` and `/tai-khoan/xoa`.

**UI-19** — Legal pages and copyright form: Routes `/dieu-khoan`, `/quyen-rieng-tu`, `/ban-quyen`; 404 and error pages with content without JavaScript.

**UI-31** — Admin: users: Routes `/quan-tri/nguoi-dung`, `/[id]`; Window for a fresh 2FA code (`lib/reauth`).

**UI-32** — Admin: settings, flags, banner, audit: Routes `/quan-tri/tinh-nang`, `/thong-bao-chung`, `/nhat-ky`.

**GV-02** — Admin: settings, flags, audit list: Handlers of the parts `admin_config` and `audit_list`.

**GV-03** — Announcement banner: Handlers of the part `announcement`.

**MO-05** — Sanctions and legal takedown: `POST /admin/users/{id}/sanctions`, `DELETE /admin/sanctions/{id}`, `POST /admin/takedowns` (part `sanctions`).

**OP-01** — Production: own user, separate database network: Service user without `sudo`; networks `edge` (web, api) and `data` (api, worker, database); roles `vocuc_app` and `vocuc_migrate`.

**OP-02** — Backups away from the machine, with a restore test: `deploy/backup/`: hourly WAL archive, nightly full backup, encrypted before upload; `restore.sh`; weekly test in CI.

**OP-07** — Limits at the door: login and made-up addresses: nginx: own zones for `/api/v1/auth/`, search and unknown addresses; `proxy.ts` limits the form of addresses.

## What to provide
One test with real server, worker, database and browser; a report.

## Maths and design
- Mails are read from Mailpit. The run also counts requests: a guest page view makes no personal request.

## File scope (only these paths may change, plus tests and reports/IC-5.md)
- `frontend/e2e/ic-5.spec.ts`
- `frontend/e2e/ic-5/**`
- `reports/IC-5.md`

## Acceptance criteria (each must map to at least one test)
1. The whole way in one run, on phone and laptop size.
2. After logout and reset, an old cookie opens nothing.
3. SECURITY.md is checked row by row for `identity`.

## Required tests
- The run described under "Maths and design".

## Spec-specific checks (Definition of Done item 7)
- The report contains the raw numbers and the commit that was tested.

## Out of scope
- New features. A failure becomes an issue for the module that causes it.

## Decisions already made (do not reopen)
- File ownership, parts and slots: docs/RELEASE-1.md §3. A missing signature is `BLOCKED: contract`, never a private workaround.
