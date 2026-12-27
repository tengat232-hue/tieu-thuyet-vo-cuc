# IC-5 — Final check of Release 1: all flows and the load test

- Layer: e2e
- Depends on: CT-03, CT-05, ID-02, MD-01, MO-01, NT-01, OP-01, OP-02, OP-03, OP-04, ST-01, ST-02, UI-01, UI-02, UI-03, UI-05, UI-06, UI-07, UI-08, UI-09, UI-10
- Status: draft (the owner approves it by merging the Release 1 plan)
- Size check: 4 parts, larger than WORKFLOW §3 allows; permitted for Release 1 by ADR-049. Build and commit one part after the other.

## Goal
- Register, confirm, log in, reset, 2FA, leave.
- The main loop of the site works from the first word to the notification.
- Reads, comments and follows arrive in statistics, rankings and control room.
- Release 1 meets its goals under load, and every exit rule is checked.

## Context pack (the ONLY things the agent reads besides this spec)
- `docs/INTEGRATION.md` §9
- `docs/ROADMAP.md` §3.3
- `docs/ARCHITECTURE.md` §6
- `work/specs/M0-24.md`

## Interfaces you can use
Section "What to provide" of [CT-03](CT-03.md), [CT-05](CT-05.md), [ID-02](ID-02.md), [MD-01](MD-01.md), [MO-01](MO-01.md), [NT-01](NT-01.md), [OP-01](OP-01.md), [OP-02](OP-02.md), [OP-03](OP-03.md), [OP-04](OP-04.md), [ST-01](ST-01.md), [ST-02](ST-02.md), [UI-01](UI-01.md), [UI-02](UI-02.md), [UI-03](UI-03.md), [UI-05](UI-05.md), [UI-06](UI-06.md), [UI-07](UI-07.md), [UI-08](UI-08.md), [UI-09](UI-09.md), [UI-10](UI-10.md).

## What to provide

### Checkpoint: accounts
One test with real server, worker, database and browser; a report.

### Checkpoint: write, review, read, talk
One test with real server, worker, database and browser; a report.

### Checkpoint: numbers and rankings
One test with real server, worker, database and browser; a report.

### Load test and exit check of Release 1
k6 scripts for reading, search, login and comments; report with all exit rules.

## Maths and design
### Checkpoint: accounts
- Mails are read from Mailpit. The run also counts requests: a guest page view makes no personal request.

### Checkpoint: write, review, read, talk
- Author writes and submits; staff approves; the page is visible; a follower is told; a reader comments on a paragraph; the author edits, and the comment stays; staff hides, and the page is gone.

### Checkpoint: numbers and rankings
- A generated day of traffic with a known result, including one attacker with changing cookies.

### Load test and exit check of Release 1
- **L4 in Release 1:** after a publish the new chapter is built exactly twice, by the two refreshes of ALGORITHMS-R1 §14, and never by a reader. (M0-24 measures v0.1.0, which refreshes once: exactly one build.)
- 1,000 readers, one page every 40 s each: 25 pages a second, plus a peak of 5 times as much for one minute after a new chapter (Little: 1,000 = 25 × 40).
- From outside the server, in a time window that the owner chooses. Medians of 3 runs.

## File scope (only these paths may change, plus tests and reports/IC-5.md)
- `load/release1/**`
- `frontend/e2e/ic-5/**`
- `reports/IC-5.md`

## Acceptance criteria (the coder covers each one with a small test of their own, unless the pack does)
1. The whole way in one run, on phone and laptop size.
2. After logout and reset, an old cookie opens nothing.
3. SECURITY.md is checked row by row for `identity`.
4. Published chapter visible within 5 s, hidden page gone within 20 s.
5. One notification, one audit row per decision.
6. The comment is still at its paragraph after the edit.
7. Displayed numbers equal the generated ones.
8. The attacker's story is not in the top 10, and it is listed as unusual.
9. The totals in Studio, ranking and control room fit together.
10. p95 of the ARCHITECTURE bar.
11. No error over 0.1%, no container over its memory limit.
12. Every exit rule has a proof or an open issue.

## Required tests
Acceptance pack, written by the chief engineer:
- `ic5.accounts`
- `ic5.write_review_read_comment`
- `ic5.numbers_and_rankings`
- `load.1000_readers`

## Spec-specific checks (Definition of Done item 7)
- The report has the raw numbers and the tested commit.

## Out of scope
- New features. A failure becomes an issue for the module that causes it.

## Decisions already made (do not reopen)
- File ownership, parts and slots: docs/RELEASE-1.md §3. A missing signature is `BLOCKED: contract`, never a private workaround.
