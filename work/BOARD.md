# Work board

Project state, gates and the module list in priority order. **Nobody edits a module's status here**, so pull requests never conflict on this file. Status is computed from files: run `python3 scripts/board.py` (all modules) or `python3 scripts/board.py --next` (what you may claim now). Only the chief engineer and the owner edit this file.

## Project state

- **Phase:** design approved; **M0 walking skeleton in progress** (docs/ROADMAP.md §2). All M0 specs written (37 modules incl. checkpoints); every row below can be claimed once its dependencies are in DONE.md.
- **Updated:** 2026-12-20. **ADR-048:** the chief engineer writes every module's acceptance tests (`acceptance/packs/<ID>/`); a module is `READY` only when its pack is on `main`.

## Gates (owner approval, see docs/WORKFLOW.md §1)

| Gate | State |
|---|---|
| (a) workflow and agent protocol (AGENTS.md) | approved 2026-12-19 |
| (c) M0 module list below | approved 2026-12-19 |
| (d) start coding | **approved 2026-12-19** for M0 modules whose spec is approved |
| integration contract (docs/INTEGRATION.md, ADR-035) | approved 2026-12-19 — specs from M0-02 on copy their interfaces from it |
| branch protection on `main`: PR required; guard, acceptance, backend, docs, vectors and mutation checks required; enforced for admins (ADR-048) | **enabled 2026-12-20** |
| server change: install nginx block + run containers on the test site (M0-22) | not yet — owner gives go-ahead when M0-22 starts |

## Statuses

Printed by `scripts/board.py`, never written here:
- `TODO`: no spec yet.
- `TESTS`: spec approved, no acceptance pack yet (ADR-048). **A coder cannot claim it; a test author can** (docs/TEST-AUTHOR-GUIDE.md).
- `READY`: `acceptance/packs/<ID>/` is on `main`; a coder can claim it once every dependency is `DONE`.
- `CLAIMED` (with `--remote`): a branch `module/<id>-*` exists.
- `DONE`: `work/done/<ID>.md` is on `main`; the module's own PR adds it.

## Modules (order = priority; `scripts/board.py --next` picks the first eligible row)

| ID | Title | Layer | Depends on | Note | Spec |
|---|---|---|---|---|---|
| M0-03 | platform: config from env + telemetry | be | M0-02 | — | [M0-03](specs/M0-03.md) |
| M0-04 | platform: DB pool, migrations, schema per module, test databases | be | M0-03, M0-25 | — | [M0-04](specs/M0-04.md) |
| M0-05 | platform: job queue, worker loop, scheduler | be | M0-04 | — | [M0-05](specs/M0-05.md) |
| M0-29 | platform: events fan-out, ModuleDef, AppState | be | M0-05, M0-27, M0-28 | — | [M0-29](specs/M0-29.md) |
| M0-05a | platform: queue safety (one run per slot, fencing, crash limit) | be | M0-05, M0-29 | must finish before IC-3 | [M0-05a](specs/M0-05a.md) |
| M0-30 | platform: PageRevalidator port + Next.js adapter + fake | be | M0-03, M0-28 | — | [M0-30](specs/M0-30.md) |
| M0-06 | server: `vocuc` binary, middleware, health/ready, OpenAPI | be | M0-04, M0-05, M0-29 | — | [M0-06](specs/M0-06.md) |
| M0-06a | server: causes in the log, one error shape, a shutdown that ends | be | M0-06, M0-09, M0-05a | must finish before M0-22 | [M0-06a](specs/M0-06a.md) |
| M0-26 | catalog: M0 schema, repositories, read facades | be | M0-29, M0-07 | — | [M0-26](specs/M0-26.md) |
| M0-08 | `GET /api/v1/stories/{slug}` | be | M0-06, M0-26 | — | [M0-08](specs/M0-08.md) |
| M0-09 | `GET /api/v1/stories/{slug}/chapters/{number}` | be | M0-08 | — | [M0-09](specs/M0-09.md) |
| M0-10 | `vocuc publish` + event `catalog.chapter_published.v1` | be | M0-26, M0-06 | — | [M0-10](specs/M0-10.md) |
| M0-34 | `vocuc add-story`: a real story from a text file | be | M0-10 | for the first production deploy | [M0-34](specs/M0-34.md) |
| M0-11 | `vocuc seed --test-data` (500 × 100) | be | M0-26, M0-28 | — | [M0-11](specs/M0-11.md) |
| M0-11a | seed: never on production; works in a read-only container | be | M0-11 | must finish before M0-22 | [M0-11a](specs/M0-11a.md) |
| M0-12 | stats: schema, aggregator, 60 s flush, partitions | be | M0-26, M0-05 | — | [M0-12](specs/M0-12.md) |
| M0-12a | stats: read partitions under the least-privilege role | be | M0-05a, M0-12 | must finish before M0-20 is used | [M0-12a](specs/M0-12a.md) |
| M0-31 | `POST /api/v1/reads` + device key + flush timer | be | M0-12a, M0-06 | — | [M0-31](specs/M0-31.md) |
| M0-18 | catalog handler `revalidate_pages` (revalidate → warm) | be | M0-10, M0-30 | — | [M0-18](specs/M0-18.md) |
| M0-33 | Architecture tests (graph, public surface, schema ownership) | be | M0-26, M0-12 | — | [M0-33](specs/M0-33.md) |
| M0-13 | Next.js skeleton, tooling, frontend CI | fe | M0-01, M0-25 | — | [M0-13](specs/M0-13.md) |
| M0-13a | JavaScript budget per page | fe | M0-13 | — | [M0-13a](specs/M0-13a.md) |
| M0-32 | API client, generated types, cache tags, error codes | fe | M0-13, M0-09 | — | [M0-32](specs/M0-32.md) |
| M0-14 | Chapter block renderer | fe | M0-32 | — | [M0-14](specs/M0-14.md) |
| M0-15 | Story page (ISR) | fe | M0-17, M0-32, M0-13a | — | [M0-15](specs/M0-15.md) |
| M0-16 | Chapter page (on-demand ISR) + read beacon | fe | M0-14, M0-15, M0-31, M0-32 | — | [M0-16](specs/M0-16.md) |
| M0-17 | Revalidation route `POST /api/revalidate` | fe | M0-32 | — | [M0-17](specs/M0-17.md) |
| M0-17a | Page cache on disk: size limit, tags survive a restart | fe | M0-15, M0-17 | must finish before M0-20 is used | [M0-17a](specs/M0-17a.md) |
| M0-19 | Container images (arm64) + release workflow | ops | M0-06, M0-13 | — | [M0-19](specs/M0-19.md) |
| M0-20 | Compose stack: limits, health checks, log rotation | ops | M0-19, M0-12a, M0-17a | — | [M0-20](specs/M0-20.md) |
| M0-21 | nginx server block for the test site (repo file, container-tested) | ops | M0-13 | — | [M0-21](specs/M0-21.md) |
| IC-1 | Checkpoint: seeded data through the API matches OpenAPI | e2e | M0-08, M0-09, M0-11 | — | [IC-1](specs/IC-1.md) |
| IC-2 | Checkpoint: Next.js renders from the API, served from ISR | e2e | IC-1, M0-15, M0-16, M0-20 | — | [IC-2](specs/IC-2.md) |
| IC-3 | Checkpoint: publish → revalidate → warm → visible, one render | e2e | IC-2, M0-05a, M0-10, M0-17, M0-18, M0-21 | — | [IC-3](specs/IC-3.md) |
| IC-4 | Checkpoint: 1,000 beacons → exact deduplicated counts | e2e | IC-1, M0-31 | — | [IC-4](specs/IC-4.md) |
| M0-22 | Deploy to the test site | ops | M0-20, M0-21, M0-11a, M0-06a | execution needs the owner's go-ahead (server change) | [M0-22](specs/M0-22.md) |
| M0-23 | k6 scripts for L1–L6 | load | M0-16 | — | [M0-23](specs/M0-23.md) |
| M0-24 | Run L1–L6 from outside the VPS; M0 report | load | M0-22, M0-23, IC-3, IC-4 | needs owner go-ahead for the run window + GitHub secret | [M0-24](specs/M0-24.md) |

## Release 1 modules (order = priority)

Plan, rules for parallel work and maths: [docs/RELEASE-1.md](../docs/RELEASE-1.md). All product modules wait for IC-3, directly or through another row; OP-01 and OP-02 wait only for M0-22.

| ID | Title | Layer | Depends on | Note | Spec |
|---|---|---|---|---|---|
| PL-01 | Ground: module crates, parts, migration list | be | IC-3 | — | [PL-01](specs/PL-01.md) |
| PL-02 | Ground: configuration, ports and dependencies of Release 1 | be | IC-3 | — | [PL-02](specs/PL-02.md) |
| PL-11 | Chapter blocks: typed in the API, verse, clean import | be | IC-3 | changes vectors first | [PL-11](specs/PL-11.md) |
| FE-01 | Ground: folders, libraries, test server | fe | IC-3 | — | [FE-01](specs/FE-01.md) |
| OP-01 | Production: own user, separate database network | ops | M0-22 | needs owner go-ahead on the server | [OP-01](specs/OP-01.md) |
| OP-02 | Backups away from the machine, with a restore test | ops | M0-22 | must finish before accounts open; needs an R2 bucket from the owner | [OP-02](specs/OP-02.md) |
| PL-05 | In-process cache | be | PL-01, PL-02 | — | [PL-05](specs/PL-05.md) |
| CT-01 | Catalog base for Release 1: split, tables, facades, API types | be | PL-01, PL-11 | — | [CT-01](specs/CT-01.md) |
| PL-07 | Access: who may call a route | be | PL-01, PL-02 | — | [PL-07](specs/PL-07.md) |
| FE-02 | Basic components | fe | FE-01 | — | [FE-02](specs/FE-02.md) |
| PL-04 | Job lanes and merged jobs | be | PL-01 | — | [PL-04](specs/PL-04.md) |
| MD-01 | Media base: tables, facades, API types | be | PL-01, PL-02 | — | [MD-01](specs/MD-01.md) |
| PL-03 | Rate limits | be | PL-01, PL-02 | — | [PL-03](specs/PL-03.md) |
| PL-06 | Exactly one effect: events and requests | be | PL-01, PL-02 | — | [PL-06](specs/PL-06.md) |
| PL-09 | Captcha and alert adapters | be | PL-02 | — | [PL-09](specs/PL-09.md) |
| PL-10 | Object store on local disk | be | PL-02 | — | [PL-10](specs/PL-10.md) |
| PL-08 | Mail over SMTP | be | PL-02 | — | [PL-08](specs/PL-08.md) |
| GV-01 | Governance base: tables, facades, API types | be | PL-01, PL-05 | — | [GV-01](specs/GV-01.md) |
| ID-01 | Identity base: tables, roles, API types | be | PL-01, PL-05 | — | [ID-01](specs/ID-01.md) |
| LB-01 | Library base: tables, facades, API types | be | PL-01, CT-01 | — | [LB-01](specs/LB-01.md) |
| FE-05 | Covers, story cards and lists | fe | FE-01, CT-01 | — | [FE-05](specs/FE-05.md) |
| CT-02 | Story counters and hot sums | be | CT-01 | — | [CT-02](specs/CT-02.md) |
| FE-06 | Chart and table | fe | FE-02 | — | [FE-06](specs/FE-06.md) |
| DS-01 | Discovery base: tables and API types | be | PL-01, CT-01 | — | [DS-01](specs/DS-01.md) |
| UI-08 | Reader: display settings | fe | FE-02 | — | [UI-08](specs/UI-08.md) |
| CT-14 | Hide, restore, take down | be | CT-01, PL-04 | — | [CT-14](specs/CT-14.md) |
| CT-03 | Genres and popular tags | be | CT-01 | — | [CT-03](specs/CT-03.md) |
| CT-09 | Studio: chapter list, new chapter, order, delete | be | CT-01, PL-07 | — | [CT-09](specs/CT-09.md) |
| CT-16 | Search inside the catalog | be | CT-01 | — | [CT-16](specs/CT-16.md) |
| CT-10 | Drafts: autosave without losing text | be | CT-01, PL-07 | — | [CT-10](specs/CT-10.md) |
| CT-12 | Keep paragraph ids after an edit | be | CT-01 | — | [CT-12](specs/CT-12.md) |
| CT-15 | Refresh pages: all kinds, twice | be | CT-01, PL-04 | — | [CT-15](specs/CT-15.md) |
| CT-04 | Story list with filters and sorting | be | CT-01 | — | [CT-04](specs/CT-04.md) |
| CT-05 | Story page data: details, chapter list, thread | be | CT-01 | — | [CT-05](specs/CT-05.md) |
| CT-06 | Become an author; author page | be | CT-01, PL-07 | — | [CT-06](specs/CT-06.md) |
| CT-13 | Milestones of a story | be | CT-01, PL-07 | — | [CT-13](specs/CT-13.md) |
| MD-02 | Upload a cover | be | MD-01, PL-07, PL-10, PL-03 | — | [MD-02](specs/MD-02.md) |
| MD-03 | Process a cover | be | MD-01, PL-04, PL-10 | — | [MD-03](specs/MD-03.md) |
| MD-04 | Serve pictures and clean up | be | MD-01, PL-10 | — | [MD-04](specs/MD-04.md) |
| OP-03 | Alerts | be | PL-02, PL-04, PL-09 | — | [OP-03](specs/OP-03.md) |
| CM-01 | Community base: tables, facades, API types | be | PL-01, CT-01, GV-01 | — | [CM-01](specs/CM-01.md) |
| NT-01 | Notification base: tables and API types | be | PL-01, ID-01 | — | [NT-01](specs/NT-01.md) |
| FE-04 | Session in the browser: me, CSRF, wishes | fe | FE-01, ID-01 | — | [FE-04](specs/FE-04.md) |
| ID-03 | Sessions and the actor of a request | be | ID-01, PL-07 | — | [ID-03](specs/ID-03.md) |
| ID-02 | Passwords and login throttling | be | ID-01 | — | [ID-02](specs/ID-02.md) |
| LB-02 | Reading progress and read chapters | be | LB-01, PL-07 | — | [LB-02](specs/LB-02.md) |
| CT-08 | Submit a story and its review state | be | CT-01, CT-02, PL-07, GV-01 | — | [CT-08](specs/CT-08.md) |
| CT-07 | Studio: create, change and delete a story | be | CT-01, CT-03, PL-06, PL-07 | — | [CT-07](specs/CT-07.md) |
| CT-11 | Publish a chapter, update a published one | be | CT-02, CT-10, CT-12, PL-04 | — | [CT-11](specs/CT-11.md) |
| DS-03 | Search endpoint | be | DS-01, CT-16, PL-03 | — | [DS-03](specs/DS-03.md) |
| DS-04 | Suggestions while typing | be | DS-01, CT-16, PL-03 | — | [DS-04](specs/DS-04.md) |
| GV-02 | Admin: settings, flags, audit list | be | GV-01, PL-07 | — | [GV-02](specs/GV-02.md) |
| GV-03 | Announcement banner | be | GV-01, PL-07 | — | [GV-03](specs/GV-03.md) |
| ID-08 | My account: read and change | be | ID-01, PL-07 | — | [ID-08](specs/ID-08.md) |
| ID-10 | Admin: find users, give roles | be | ID-01, PL-07, GV-01 | — | [ID-10](specs/ID-10.md) |
| LB-03 | Bookshelf | be | LB-01, PL-07 | — | [LB-03](specs/LB-03.md) |
| LB-05 | Bookmarks | be | LB-01, PL-07 | — | [LB-05](specs/LB-05.md) |
| UI-09 | Reader: bars, chapter list, next chapter | fe | UI-08, CT-01 | — | [UI-09](specs/UI-09.md) |
| OP-05 | Watch from outside; full nightly checks | ops | OP-03 | — | [OP-05](specs/OP-05.md) |
| OP-06 | CDN purge and domain | be | PL-02, CT-15 | needs a domain and an account from the owner | [OP-06](specs/OP-06.md) |
| FE-03 | Header, navigation, footer, banner | fe | FE-02, GV-01, NT-01 | — | [FE-03](specs/FE-03.md) |
| MO-01 | Moderation base: cases and their order | be | PL-01, CT-01, CM-01, GV-01 | — | [MO-01](specs/MO-01.md) |
| ST-01 | Statistics base for Release 1 | be | PL-01, CT-01, LB-01, CM-01 | — | [ST-01](specs/ST-01.md) |
| UI-12 | Comments | fe | FE-02, FE-04, CM-01 | — | [UI-12](specs/UI-12.md) |
| CM-04 | Hide and restore comments | be | CM-01, PL-07, GV-01 | — | [CM-04](specs/CM-04.md) |
| ID-05 | Login, logout, CSRF cookie | be | ID-02, ID-03 | — | [ID-05](specs/ID-05.md) |
| ID-09 | Sanctions: suspend and ban | be | ID-03 | — | [ID-09](specs/ID-09.md) |
| UI-16 | New password; account page | fe | FE-02, FE-04, ID-01 | — | [UI-16](specs/UI-16.md) |
| UI-26 | Studio: editor with autosave | fe | FE-02, FE-04, CT-01, PL-11 | — | [UI-26](specs/UI-26.md) |
| UI-22 | Studio: chapters | fe | FE-02, FE-04, CT-01 | — | [UI-22](specs/UI-22.md) |
| CM-02 | Write, change and delete comments | be | CM-01, PL-06, PL-07 | — | [CM-02](specs/CM-02.md) |
| CM-03 | Read comments and counts | be | CM-01 | — | [CM-03](specs/CM-03.md) |
| CM-05 | Ratings | be | CM-01, PL-07 | — | [CM-05](specs/CM-05.md) |
| CM-06 | Follow stories and authors | be | CM-01, PL-07 | — | [CM-06](specs/CM-06.md) |
| CM-07 | Studio: comments on my stories | be | CM-01, PL-07 | — | [CM-07](specs/CM-07.md) |
| ID-04 | Register and confirm the e-mail address | be | ID-02, PL-08, PL-09 | — | [ID-04](specs/ID-04.md) |
| ID-06 | Forgotten and changed passwords | be | ID-02, ID-03, PL-08 | — | [ID-06](specs/ID-06.md) |
| ID-11 | Delete an account | be | ID-03, PL-06 | — | [ID-11](specs/ID-11.md) |
| ID-12 | Create the owner on the command line | be | ID-01, ID-02 | — | [ID-12](specs/ID-12.md) |
| LB-04 | One personal call per story page | be | LB-01, CM-01, PL-07 | — | [LB-04](specs/LB-04.md) |
| NT-02 | Tell followers about new chapters | be | NT-01, CM-01, CT-01, PL-04 | — | [NT-02](specs/NT-02.md) |
| NT-03 | Read notifications | be | NT-01, PL-07 | — | [NT-03](specs/NT-03.md) |
| UI-15 | Register, log in, confirm | fe | FE-02, FE-04, ID-01 | — | [UI-15](specs/UI-15.md) |
| UI-21 | Studio: cover upload | fe | FE-02, FE-04, MD-01 | — | [UI-21](specs/UI-21.md) |
| UI-23 | Studio: milestones | fe | FE-02, FE-04, CT-01 | — | [UI-23](specs/UI-23.md) |
| CO-01 | Control room: numbers and 24-hour chart | be | ST-01, MO-01, GV-01, PL-07 | — | [CO-01](specs/CO-01.md) |
| ST-02 | Trusted reads | be | ST-01, LB-02, PL-03 | — | [ST-02](specs/ST-02.md) |
| UI-02 | Story page | fe | FE-03, FE-04, FE-05, CT-01, LB-01 | — | [UI-02](specs/UI-02.md) |
| MO-03 | The queue: list, details, claim | be | MO-01, PL-07 | — | [MO-03](specs/MO-03.md) |
| OP-04 | One page cache for guests and members | ops | FE-03 | the server change needs owner go-ahead | [OP-04](specs/OP-04.md) |
| UI-31 | Admin: users | fe | FE-03, FE-04, FE-06, ID-01, MO-01 | — | [UI-31](specs/UI-31.md) |
| ID-07 | Two-factor authentication | be | ID-05 | — | [ID-07](specs/ID-07.md) |
| MO-02 | Reports and copyright form | be | MO-01, PL-07, PL-09 | — | [MO-02](specs/MO-02.md) |
| MO-05 | Sanctions and legal takedown | be | MO-01, ID-09, CT-14, PL-07 | — | [MO-05](specs/MO-05.md) |
| MO-06 | Cases that open by themselves | be | MO-01, CT-08 | — | [MO-06](specs/MO-06.md) |
| NT-04 | Tell authors about decisions | be | NT-01, MO-01 | — | [NT-04](specs/NT-04.md) |
| ST-03 | Counts from comments, follows and ratings | be | ST-01, CT-02, PL-06 | — | [ST-03](specs/ST-03.md) |
| ST-04 | Readers online and samples | be | ST-01, PL-03 | — | [ST-04](specs/ST-04.md) |
| ST-05 | Studio statistics and reader heat | be | ST-01, PL-07 | — | [ST-05](specs/ST-05.md) |
| UI-01 | Home page | fe | FE-03, FE-05, DS-01, CT-01, LB-01 | — | [UI-01](specs/UI-01.md) |
| UI-03 | Genre stars and browsing | fe | FE-03, FE-05, CT-01 | — | [UI-03](specs/UI-03.md) |
| UI-04 | Search | fe | FE-03, FE-05, DS-01 | — | [UI-04](specs/UI-04.md) |
| UI-05 | Rankings page | fe | FE-03, FE-05, DS-01 | — | [UI-05](specs/UI-05.md) |
| UI-10 | Reader: progress, thread, read signals | fe | UI-08, LB-01, ST-01 | — | [UI-10](specs/UI-10.md) |
| UI-11 | Reader: paragraph comments | fe | UI-12, UI-08, CM-01 | — | [UI-11](specs/UI-11.md) |
| UI-13 | Bookshelf | fe | FE-03, FE-04, FE-05, LB-01 | — | [UI-13](specs/UI-13.md) |
| UI-14 | Author page | fe | FE-03, FE-05, CT-01, CM-01 | — | [UI-14](specs/UI-14.md) |
| UI-17 | Two-factor setup; delete account | fe | UI-16 | — | [UI-17](specs/UI-17.md) |
| UI-18 | Notifications | fe | FE-03, FE-04, NT-01 | — | [UI-18](specs/UI-18.md) |
| UI-19 | Legal pages and copyright form | fe | FE-02, FE-03, MO-01 | — | [UI-19](specs/UI-19.md) |
| UI-20 | Studio: frame, my stories, story form | fe | FE-02, FE-03, FE-04, CT-01 | — | [UI-20](specs/UI-20.md) |
| UI-24 | Studio: statistics | fe | FE-04, FE-06, ST-01 | — | [UI-24](specs/UI-24.md) |
| UI-25 | Studio: comments | fe | UI-12 | — | [UI-25](specs/UI-25.md) |
| UI-27 | Studio: publish | fe | UI-26 | — | [UI-27](specs/UI-27.md) |
| UI-28 | Moderation queue | fe | FE-02, FE-03, FE-04, MO-01 | — | [UI-28](specs/UI-28.md) |
| CO-02 | Control room: activity | be | CO-01 | — | [CO-02](specs/CO-02.md) |
| DS-02 | Rankings with movement | be | DS-01, CT-02, ST-02, PL-04 | — | [DS-02](specs/DS-02.md) |
| MO-04 | Decide a case | be | MO-03, CT-08, CT-14, CM-04 | — | [MO-04](specs/MO-04.md) |
| OP-07 | Limits at the door: login and made-up addresses | ops | OP-04 | the server change needs owner go-ahead | [OP-07](specs/OP-07.md) |
| ST-06 | Unusual traffic | be | ST-02 | — | [ST-06](specs/ST-06.md) |
| UI-06 | Story thread | fe | UI-02 | — | [UI-06](specs/UI-06.md) |
| UI-07 | Shelf, follow, rate | fe | UI-02, CM-01 | — | [UI-07](specs/UI-07.md) |
| UI-29 | Control room | fe | FE-03, FE-04, FE-06, CO-01 | — | [UI-29](specs/UI-29.md) |
| UI-32 | Admin: settings, flags, banner, audit | fe | FE-03, UI-31, GV-01 | — | [UI-32](specs/UI-32.md) |
| IC-5 | Checkpoint: accounts | e2e | ID-04, ID-05, ID-06, ID-07, ID-08, ID-10, ID-11, ID-12, UI-15, UI-16, UI-17, UI-19, UI-31, UI-32, GV-02, GV-03, MO-05, OP-01, OP-02, OP-07 | accounts open only after this | [IC-5](specs/IC-5.md) |
| IC-6 | Checkpoint: write, review, read, talk | e2e | CT-07, CT-08, CT-11, CT-15, MD-03, MD-04, MO-03, MO-04, MO-06, NT-02, NT-03, CM-02, CM-03, UI-02, UI-11, UI-18, UI-20, UI-21, UI-22, UI-23, UI-25, UI-27, UI-28, UI-06, UI-07, UI-09, UI-14, CT-05, CT-06, CT-09, CT-13, CM-04, CM-06, CM-07, MO-02, MD-02, NT-04, PL-10 | — | [IC-6](specs/IC-6.md) |
| IC-7 | Checkpoint: numbers and rankings | e2e | ST-02, ST-03, ST-04, ST-05, ST-06, DS-02, DS-03, DS-04, CO-02, CT-03, CT-04, CM-05, LB-03, LB-04, LB-05, UI-01, UI-03, UI-04, UI-05, UI-10, UI-13, UI-24, UI-29 | — | [IC-7](specs/IC-7.md) |
| LT-01 | Load test and exit check of Release 1 | load | IC-5, IC-6, IC-7, OP-05, OP-06, CT-17, CT-18, UI-30 | needs owner go-ahead for the time window | [LT-01](specs/LT-01.md) |
| MD-05 | Read TXT and Markdown | be | MD-01, PL-11 | second half of the release | [MD-05](specs/MD-05.md) |
| MD-06 | Read DOCX and EPUB | be | MD-01, PL-11 | second half of the release | [MD-06](specs/MD-06.md) |
| CT-18 | Export a story | be | CT-01, PL-04, PL-07 | second half of the release | [CT-18](specs/CT-18.md) |
| CT-17 | Import a file into chapters | be | CT-09, MD-05, MD-06 | second half of the release | [CT-17](specs/CT-17.md) |
| UI-30 | Studio: import and export | fe | UI-22, CT-17, CT-18 | second half of the release | [UI-30](specs/UI-30.md) |

## Release 1 epics (ADR-043; split into the modules above on 2026-12-24)

| Epic | Prefix | Depends on | Content (details: reports/02-architecture-gap-review.md G5) |
|---|---|---|---|
| E1 Platform completion | PL- | M0 | sessions store, rate limits, cache, counters, event fan-out, ports |
| E2 Governance | GV- | E1 | audit, settings, flags, announcement |
| E3 Identity | ID- | E2 | auth, email verify/reset, CSRF, roles + bundles, 2FA, sanctions, deletion (phone verification deferred, ADR-036) |
| E4 Media | MD- | E3 | presigned uploads, validation, processing, variants, OG image, DOCX/EPUB/TXT/MD import, author exports (MEDIA.md §12, v1 row) |
| E5 Catalog | CT- | E3, E4 | genres, tags, author profile, Studio CRUD, autosave, publish, milestones, search, listings |
| E6 Library | LB- | E5 | shelf, progress, read markers, bookmarks, guest merge |
| E7 Community | CM- | E5 | paragraph comments, replies, author replies, ratings, follows |
| E8 Stats | ST- | E6, E7 | counters, daily stats, heat, presence, Studio stats |
| E9 Discovery | DS- | E8 | rankings with movement, search endpoints, related stories |
| E10 Notify | NT- | E7 | new-chapter fan-out, notifications, auth emails |
| E11 Moderation | MO- | E7 | reports, queue, decisions, pre-review, takedown |
| E12 Console | CO- | E8, E11 | control-room endpoints |
| E13 Frontend foundation | FE- | M0 | production tokens, shells, navigation, error dictionary, motion primitives |
| E14 Screens | UI- | E13 + backend epics | approved prototype screens as components and sub-pages |
| E15 Operations | OP- | M0 | production Compose, Cloudflare, R2 backups + restore drill, alerts, runbook, deploy script |
| E16 Integration and launch | IC-, LT- | all | flow checkpoints, load tests, security review, legal gate |
