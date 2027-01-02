# Release 1: modules for parallel work

Status: proposed (2026-12-24). The owner approves it by merging the pull request.
Scope: [ROADMAP.md](ROADMAP.md) §3, unchanged. Maths: [ALGORITHMS-R1.md](ALGORITHMS-R1.md). One spec per module: `work/specs/<ID>.md`.

## 1. The idea in short

Release 1 is cut into **40 modules** with **186 acceptance tests**. (178 until 2026-12-26; one more came from the corrections of PL-02, five from the security issues #300 to #308, and two on 2026-12-27 from OP-04, which no module had covered. The first draft had 133 modules and 479 tests; the owner asked for fewer.)

1. **Contracts first.** CN-01, CN-02 and CN-03 create all tables, function signatures, routes and API types, but no features. After them, backend features and pages start together. Pages are tested against a fake API made from the same types.
2. **One owner per file.** `python3 docs/release-1/sim/plan.py` checks that two modules that can run at the same time never own the same file. A module may visit a file of another one if its File scope says `(only …)` and names the lines.
3. **Few acceptance tests, at the dangerous places:** counters, login, lost text, wrong rights, jobs that run twice. At most 8 per module. Smaller things are covered by the coder's own small tests, and the mutation check shows whether those are good enough. What each test does: [release-1/tests/](release-1/tests/README.md).

## 2. Order

| Wave | Modules |
|---|---|
| 0 | PL-01, FE-01, OP-01 |
| 1 | CN-01, PL-02, PL-03, OP-04 |
| 2 | CN-02, ID-01, MD-01, OP-02 |
| 3 | CN-03, CT-01, CT-04, ID-03, ID-02 |
| 4 | CM-02, CM-01, FE-02, LB-01, CT-05, NT-01, ST-02 |
| 5 | CT-02, CT-03, OP-03, ST-01, UI-01, UI-02, UI-03, UI-04, UI-06, UI-07, UI-08, UI-09, UI-10 |
| 6 | MO-01, MD-02, UI-05 |
| 7 | IC-5 |

A module starts as soon as its own dependencies are merged. If every module took the same time:

| Coders at the same time | 1 | 3 | 5 | 8 | 10 | no limit |
|---|---|---|---|---|---|---|
| Rounds | 40 | 14 | 10 | 8 | 8 | 8 |

- **5 to 8 coders are sensible.** More than 8 save nothing.
- **Start with PL-01, FE-01 and OP-01.** The contracts come one after the other, so the first four rounds have little parallel work; most of it is in waves 4 and 5.
- MD-02 (import and export) stands last. Nothing waits for it, so it can move to a later release.

## 3. Rules that keep modules apart

- **Parts:** `backend/crates/modules/<area>/src/parts/<part>/` belongs to one module. PL-01 creates the crates, the contract modules create the empty parts.
- **Slots:** a page creates empty features and places them; other modules fill only `frontend/src/features/<name>/`. UI-04 has the slot for paragraph comments, which UI-05 fills; FE-02 has the slots for the search field (UI-02) and the story comments (UI-05).
- **Features do not import each other.** Common things are in `components/` or `lib/` and have one owner.
- **Migrations** are only in PL-01, PL-02 and the contract modules, with fixed numbers 0010–0021, each for its own schema.
- **Generated files** (`openapi.json`, `schema.ts`, `Cargo.lock`): after a conflict take `main` and generate again. Never merge them by hand.
- **A signature is missing or wrong:** stop with `BLOCKED: contract`. The chief engineer changes the contract in a small pull request.
- **A module is large:** build it part by part, in the order of the spec, one commit per part. If it does not fit one session, the next session continues on the same branch.
- **A facade that is not built yet** returns `server.not_built`. `scripts/check-release.py` refuses a release while one exists.

## 4. Changes to earlier documents

This plan changes some earlier decisions. **Merging it approves them.** The texts of INTEGRATION, API and DATA-MODEL are updated in the pull request that brings the pack of the module named here.

| # | Before | Now | Why | Module |
|---|---|---|---|---|
| 1 | every save makes a revision | one draft row; a revision only when publishing | about 700 rows for 2 hours of writing | CT-03 |
| 2 | save 5 s after typing stops | 2 s after, at the latest every 15 s | a fast writer never stops for 5 s | UI-09 |
| 3 | a chapter can go to review | only the story is reviewed; chapters of an unapproved story are not visible | API §2 and DOMAIN §3 disagree; one waiting state is enough | CT-02, CT-03 |
| 4 | arrows compare with the previous list | with yesterday, 7 or 30 days ago | hot is computed every 10 minutes, so arrows would show 0 | ST-01 |
| 5 | rankings use all reads | trusted reads: one address range adds at most about 117 a day per story | #124 | ST-01 |
| 6 | search by trigrams of the title | word by word, one typing error, own narrow table | #125 | CT-05 |
| 7 | queue by priority | by deadline | with priorities a harmless case can wait forever | CN-03 |
| 8 | covers go straight to R2 | through the API, at most 5 MB | Release 1 keeps covers on local disk | MD-01 |
| 9 | a job key like "refresh story X" is forbidden | allowed with `enqueue_merged` | the rule had one reason, lost changes, and that is solved | PL-01 |
| 10 | unusual reads open a moderation case | they are listed in the control room | `moderation` may not use `stats` | ST-01, ST-02 |
| 11 | `GET /stories/{slug}/thread` in discovery | in catalog | it needs only catalog tables | CT-01 |
| 12 | page of hidden content answers 410 | page 404, API 410 | Next.js cannot send 410 from a page | UI-03 |
| 13 | — | new event `community.comment_visibility.v1`; field `first` in the follow, rating and comment events | counters after hiding; one vote per reader | CN-03 |
| 14 | components by kind only | also `src/features/<name>/` | one owner per folder | FE-01 |

## 5. Modules

| Module | What | Depends on | Acceptance tests |
|---|---|---|---|
| [PL-01](../work/specs/PL-01.md) | Ground: crates, parts, settings, ports, job lanes | IC-3 | 8 |
| [PL-02](../work/specs/PL-02.md) | Request protection: limits, cache, access, one effect per request | PL-01 | 11 |
| [PL-03](../work/specs/PL-03.md) | Adapters: mail, captcha, alerts, file store | PL-01 | 4 |
| [CN-01](../work/specs/CN-01.md) | Contracts 1: governance, accounts, media | PL-01 | 5 |
| [CN-02](../work/specs/CN-02.md) | Contracts 2: chapter blocks, catalog, library | CN-01 | 4 |
| [CN-03](../work/specs/CN-03.md) | Contracts 3: community, statistics, rankings, notifications, moderation, control room | CN-02 | 5 |
| [ID-01](../work/specs/ID-01.md) | Log in: passwords, sessions, owner account | CN-01, PL-02 | 7 |
| [ID-02](../work/specs/ID-02.md) | Register, new password, my account, leaving | ID-01, ID-03, PL-03 | 8 |
| [ID-03](../work/specs/ID-03.md) | Two-factor login, sanctions and the admin area | ID-01 | 9 |
| [MD-01](../work/specs/MD-01.md) | Covers: upload, process, serve | CN-01, PL-02, PL-03 | 5 |
| [CT-01](../work/specs/CT-01.md) | Public catalog: genres, lists, story data | CN-02 | 3 |
| [CT-02](../work/specs/CT-02.md) | Studio stories: author, story, review state, milestones | CM-02, CT-01 | 6 |
| [CT-03](../work/specs/CT-03.md) | Writing: chapters, drafts, publishing, paragraph ids | CM-02 | 7 |
| [CT-04](../work/specs/CT-04.md) | Hiding content and refreshing pages | CN-02 | 4 |
| [CT-05](../work/specs/CT-05.md) | Search and suggestions | CN-03, PL-02 | 4 |
| [LB-01](../work/specs/LB-01.md) | Bookshelf, progress, bookmarks | CN-03, PL-02 | 5 |
| [CM-01](../work/specs/CM-01.md) | Comments | CN-03, PL-02 | 5 |
| [CM-02](../work/specs/CM-02.md) | Ratings, follows and story counters | CN-03, PL-02 | 6 |
| [ST-01](../work/specs/ST-01.md) | Trusted reads, rankings, unusual traffic | CM-02, LB-01 | 5 |
| [ST-02](../work/specs/ST-02.md) | Readers online, Studio statistics, control room | CN-03, PL-02 | 4 |
| [NT-01](../work/specs/NT-01.md) | Notifications | CN-03, PL-02 | 4 |
| [MO-01](../work/specs/MO-01.md) | Moderation: reports, queue, decisions, sanctions | CM-01, CT-02, CT-04, ID-03, PL-03 | 7 |
| [FE-01](../work/specs/FE-01.md) | Frontend ground and basic components | IC-3 | 5 |
| [FE-02](../work/specs/FE-02.md) | Page frame, session, story cards, chart and table | CN-03, FE-01 | 4 |
| [UI-01](../work/specs/UI-01.md) | Home and rankings | FE-02 | 2 |
| [UI-02](../work/specs/UI-02.md) | Genres and search | FE-02 | 2 |
| [UI-03](../work/specs/UI-03.md) | Story page, thread, buttons, author page | FE-02 | 4 |
| [UI-04](../work/specs/UI-04.md) | Reader | CN-03, FE-01, FE-02 | 3 |
| [UI-05](../work/specs/UI-05.md) | Comments in all places | FE-02, UI-04 | 3 |
| [UI-06](../work/specs/UI-06.md) | Bookshelf and notifications | FE-02 | 2 |
| [UI-07](../work/specs/UI-07.md) | Account pages and legal pages | FE-02 | 4 |
| [UI-08](../work/specs/UI-08.md) | Studio: stories, chapters, statistics | FE-02 | 5 |
| [UI-09](../work/specs/UI-09.md) | Studio: editor and publishing | FE-02 | 3 |
| [UI-10](../work/specs/UI-10.md) | Staff: queue, control room, admin | FE-02 | 4 |
| [OP-01](../work/specs/OP-01.md) | Separate database network, hourly backups | M0-22 | 2 |
| [OP-02](../work/specs/OP-02.md) | Alerts and nightly checks | PL-03 | 2 |
| [OP-03](../work/specs/OP-03.md) | Edge: shared page cache, limits, CDN | CT-04, FE-02 | 3 |
| [OP-04](../work/specs/OP-04.md) | Volume for covers, and the new settings in the containers | PL-01, OP-01 | 2 |
| [IC-5](../work/specs/IC-5.md) | Final check of Release 1: all flows and the load test | all others except MD-02 | 4 |
| [MD-02](../work/specs/MD-02.md) | Import and export of files | CT-03, UI-08 | 6 |

## 6. What is still open

**Needed from the owner**

| What | For | At the latest |
|---|---|---|
| the installation of the daily backup on the server and the second machine (M0-36) | OP-01 | before the first real story, at the latest before accounts open |
| a mail service and a sender address | PL-03 on the real site | before accounts open |
| approval of terms, privacy and copyright texts | UI-07 | before accounts open |
| own domain and Cloudflare account | OP-03 | before the load test with 1,000 readers |
| who backs up the covers. OP-01 leaves them out, and no module has the task. Proposal: a part of its own after MD-01, the originals only, encrypted, to the second machine; the other sizes can be made again | MD-01 on the real site | before the first real cover |
| go-ahead for each change on the server | OP-01, OP-03, OP-04, IC-5 | when the module is merged |

**Not proven yet**
- Search under 30 ms with 50,000 stories (CT-05 measures it).
- The list of known migrations as a compile-time constant (PL-01).
- That the HTML is equal for guests and members (FE-02 proves it, OP-03 depends on it).
- All simulations use invented data. After the first weeks the limits of ALGORITHMS-R1 §8 and §9 must be compared with real reads.

**The price of fewer modules**
- Each module is about three to four times as large as WORKFLOW §3 allows, so a review takes longer, and a mistake is found later.
- One check at the end (IC-5) replaces four. The chief engineer therefore runs its account part as soon as ID-01, ID-02 and UI-07 are merged; accounts do not open before that.
- On a small site one address range can still reach the top 10 (ALGORITHMS-R1 §8). In the first months a person should look at the rankings.
