# Release 1: modules for parallel work

Status: proposed (2026-12-24). The owner approves it by merging the pull request.
Scope: [ROADMAP.md](ROADMAP.md) §3, unchanged. Maths: [ALGORITHMS-R1.md](ALGORITHMS-R1.md). One spec per module: `work/specs/<ID>.md`.

## 1. The idea in short

Release 1 is cut into **133 small modules**. Three decisions make them independent:

1. **Contract first.** Each backend area has a base module (`…-01`): all tables, function signatures, routes and API types, but no features. After it is merged, its features, its pages and the areas that use it can all start. Pages are tested against a fake API made from the same types.
2. **One owner per file.** Each feature has its own folder ("part"). No two modules that can run at the same time own the same file; `python3 docs/release-1/sim/plan.py` checks it.
3. **Shared lists are prepared once**, by PL-01, PL-02 and FE-01. After that nobody edits a common module list, dictionary, dependency list or migration list.

## 2. Order

| Wave | Modules | Which |
|---|---|---|
| 0 | 6 | FE-01, OP-01, OP-02, PL-01, PL-02, PL-11 |
| 1 | 11 | CT-01, FE-02, MD-01, PL-03, PL-04, PL-05, PL-06, PL-07, PL-08, PL-09, PL-10 |
| 2 | 26 | CT-02, CT-03, CT-04, CT-05, CT-06, CT-09, CT-10, CT-12, CT-13, CT-14, CT-15, CT-16, CT-18, DS-01, FE-05, FE-06, GV-01, ID-01, LB-01, MD-02, MD-03, MD-04, MD-05, MD-06, OP-03, UI-08 |
| 3 | 21 | CM-01, CT-07, CT-08, CT-11, CT-17, DS-03, DS-04, FE-04, GV-02, GV-03, ID-02, ID-03, ID-08, ID-10, LB-02, LB-03, LB-05, NT-01, OP-05, OP-06, UI-09 |
| 4 | 25 | CM-02, CM-03, CM-04, CM-05, CM-06, CM-07, FE-03, ID-04, ID-05, ID-06, ID-09, ID-11, ID-12, LB-04, MO-01, NT-02, NT-03, ST-01, UI-12, UI-15, UI-16, UI-21, UI-22, UI-23, UI-26 |
| 5 | 31 | CO-01, ID-07, MO-02, MO-03, MO-05, MO-06, NT-04, OP-04, ST-02, ST-03, ST-04, ST-05, UI-01, UI-02, UI-03, UI-04, UI-05, UI-10, UI-11, UI-13, UI-14, UI-17, UI-18, UI-19, UI-20, UI-24, UI-25, UI-27, UI-28, UI-30, UI-31 |
| 6 | 9 | CO-02, DS-02, MO-04, OP-07, ST-06, UI-06, UI-07, UI-29, UI-32 |
| 7 | 3 | IC-5, IC-6, IC-7 |
| 8 | 1 | LT-01 |

A wave is the earliest moment, not a barrier: a module starts as soon as its own dependencies are merged.

**If every module took the same time**, this many rounds would be needed:

| Coders at the same time | 1 | 3 | 5 | 10 | 20 | no limit |
|---|---|---|---|---|---|---|
| Rounds | 133 | 45 | 28 | 15 | 10 | 9 |

- **About 10 coders are the sensible maximum:** 15 rounds. 20 coders save only 5 more, because 9 rounds are the longest chain and cannot be shortened by more people. These are rounds, not days, and reviews are not counted.
- The longest chain starts with PL-01 → PL-05 → GV-01 or ID-01. **Start PL-01, PL-02, PL-11 and FE-01 first**, with the most careful coders.
- `work/BOARD.md` is sorted by this order, so `scripts/board.py --next` always gives the most urgent module.
- **The bottleneck is the acceptance packs.** Every module needs one before a coder may start (ADR-048). With 10 coders, 10 packs per round are needed. Packs for wave n + 1 are written while wave n is coded.
- MD-05, MD-06, CT-17, CT-18 and UI-30 (import and export) stand last on the board: nothing else waits for them. If time is short, they are the first candidates to move to a later release.

```mermaid
flowchart LR
  G[PL-01 PL-02 PL-11 FE-01<br/>ground] --> P[PL-03 … PL-10<br/>platform]
  G --> B[Base modules<br/>GV ID MD CT LB CM ST DS NT MO CO]
  G --> F[FE-02 … FE-06<br/>frontend base]
  P --> H[Backend features<br/>one part each]
  B --> H
  B --> U[Pages UI-01 … UI-32<br/>against the fake API]
  F --> U
  H --> C[IC-5 IC-6 IC-7]
  U --> C
  O[OP-01 … OP-07] --> C
  C --> L[LT-01]
```

## 3. Rules that keep modules apart

**Parts.** `backend/crates/modules/<area>/src/parts/<part>/` holds the handlers, use cases and queries of one feature, and one `ModuleDef`. The base module creates the empty parts and their list; a feature fills only its own folder.

**Slots.** A page creates empty features and places them. UI-02 has slots for the thread and the buttons, UI-08 for the bars, the progress and the comments, FE-03 for the search field, UI-26 for publishing. The feature modules fill only `frontend/src/features/<name>/`.

**Features do not import each other.** Common things are in `components/` or `lib/` and have one owner.

**Migrations.** Only PL-04, PL-06 and the base modules have one, with a fixed number (0010–0021). They touch only their own schema, so the order of merging does not matter.

**Generated files** (`openapi.json`, `schema.ts`, `Cargo.lock`) change in the base modules. After a conflict: take `main`, generate again, commit. Never merge them by hand.

**A signature is missing or wrong:** stop with `BLOCKED: contract`. The chief engineer changes the contract in a small pull request of its own (INTEGRATION §10). No private workaround.

**A facade that is not built yet** returns `server.not_built`. `vocuc check --release` refuses a release while one exists.

## 4. Changes to earlier documents

This plan changes some earlier decisions. **Merging it approves them.** The texts of INTEGRATION, API and DATA-MODEL are updated in the pull request that brings the pack of the module named here.

| # | Before | Now | Why | Module |
|---|---|---|---|---|
| 1 | every save makes a revision | one draft row; a revision only when publishing | about 700 rows for 2 hours of writing | CT-10 |
| 2 | save 5 s after typing stops | 2 s after, at the latest every 15 s | a fast writer never stops for 5 s | UI-26 |
| 3 | a chapter can go to review | only the story is reviewed; chapters of an unapproved story are not visible | API §2 and DOMAIN §3 disagree; one waiting state is enough | CT-08, CT-11 |
| 4 | arrows compare with the previous list | with yesterday, 7 or 30 days ago | hot is computed every 10 minutes, so arrows would show 0 | DS-02 |
| 5 | rankings use all reads | trusted reads: one address range adds at most about 117 a day per story | #124 | ST-02 |
| 6 | search by trigrams of the title | word by word, one typing error, own narrow table | #125 | CT-16 |
| 7 | queue by priority | by deadline | with priorities a harmless case can wait forever | MO-01 |
| 8 | covers go straight to R2 | through the API, at most 5 MB | Release 1 keeps covers on local disk | MD-02 |
| 9 | a job key like "refresh story X" is forbidden | allowed with `enqueue_merged` | the rule had one reason, lost changes, and that is solved | PL-04 |
| 10 | unusual reads open a moderation case | they are listed in the control room | `moderation` may not use `stats` | ST-06, CO-01 |
| 11 | `GET /stories/{slug}/thread` in discovery | in catalog | it needs only catalog tables | CT-05 |
| 12 | page of hidden content answers 410 | page 404, API 410 | Next.js cannot send 410 from a page | UI-02 |
| 13 | — | new event `community.comment_visibility.v1`; field `first` in the follow, rating and comment events | counters after hiding; one vote per reader | CM-01 |
| 14 | components by kind only | also `src/features/<name>/` | one owner per folder | FE-01 |

## 5. Modules

### Platform (PL, 11)

| Module | What | Wave | Depends on | Maths |
|---|---|---|---|---|
| [PL-01](../work/specs/PL-01.md) | Ground: module crates, parts, migration list | 0 | IC-3 | — |
| [PL-02](../work/specs/PL-02.md) | Ground: configuration, ports and dependencies of Release 1 | 0 | IC-3 | — |
| [PL-03](../work/specs/PL-03.md) | Rate limits | 1 | PL-01, PL-02 | §1 |
| [PL-04](../work/specs/PL-04.md) | Job lanes and merged jobs | 1 | PL-01 | §2 |
| [PL-05](../work/specs/PL-05.md) | In-process cache | 1 | PL-01, PL-02 | §3 |
| [PL-06](../work/specs/PL-06.md) | Exactly one effect: events and requests | 1 | PL-01, PL-02 | §4 |
| [PL-07](../work/specs/PL-07.md) | Access: who may call a route | 1 | PL-01, PL-02 | — |
| [PL-08](../work/specs/PL-08.md) | Mail over SMTP | 1 | PL-02 | — |
| [PL-09](../work/specs/PL-09.md) | Captcha and alert adapters | 1 | PL-02 | — |
| [PL-10](../work/specs/PL-10.md) | Object store on local disk | 1 | PL-02 | — |
| [PL-11](../work/specs/PL-11.md) | Chapter blocks: typed in the API, verse, clean import | 0 | IC-3 | — |

### Governance (GV, 3)

| Module | What | Wave | Depends on | Maths |
|---|---|---|---|---|
| [GV-01](../work/specs/GV-01.md) | Governance base: tables, facades, API types | 2 | PL-01, PL-05 | — |
| [GV-02](../work/specs/GV-02.md) | Admin: settings, flags, audit list | 3 | GV-01, PL-07 | — |
| [GV-03](../work/specs/GV-03.md) | Announcement banner | 3 | GV-01, PL-07 | — |

### Accounts (ID, 12)

| Module | What | Wave | Depends on | Maths |
|---|---|---|---|---|
| [ID-01](../work/specs/ID-01.md) | Identity base: tables, roles, API types | 2 | PL-01, PL-05 | — |
| [ID-02](../work/specs/ID-02.md) | Passwords and login throttling | 3 | ID-01 | §5 |
| [ID-03](../work/specs/ID-03.md) | Sessions and the actor of a request | 3 | ID-01, PL-07 | §3 |
| [ID-04](../work/specs/ID-04.md) | Register and confirm the e-mail address | 4 | ID-02, PL-08, PL-09 | — |
| [ID-05](../work/specs/ID-05.md) | Login, logout, CSRF cookie | 4 | ID-02, ID-03 | §5 |
| [ID-06](../work/specs/ID-06.md) | Forgotten and changed passwords | 4 | ID-02, ID-03, PL-08 | — |
| [ID-07](../work/specs/ID-07.md) | Two-factor authentication | 5 | ID-05 | §6 |
| [ID-08](../work/specs/ID-08.md) | My account: read and change | 3 | ID-01, PL-07 | — |
| [ID-09](../work/specs/ID-09.md) | Sanctions: suspend and ban | 4 | ID-03 | — |
| [ID-10](../work/specs/ID-10.md) | Admin: find users, give roles | 3 | ID-01, PL-07, GV-01 | — |
| [ID-11](../work/specs/ID-11.md) | Delete an account | 4 | ID-03, PL-06 | — |
| [ID-12](../work/specs/ID-12.md) | Create the owner on the command line | 4 | ID-01, ID-02 | — |

### Pictures and files (MD, 6)

| Module | What | Wave | Depends on | Maths |
|---|---|---|---|---|
| [MD-01](../work/specs/MD-01.md) | Media base: tables, facades, API types | 1 | PL-01, PL-02 | — |
| [MD-02](../work/specs/MD-02.md) | Upload a cover | 2 | MD-01, PL-07, PL-10, PL-03 | — |
| [MD-03](../work/specs/MD-03.md) | Process a cover | 2 | MD-01, PL-04, PL-10 | §19 |
| [MD-04](../work/specs/MD-04.md) | Serve pictures and clean up | 2 | MD-01, PL-10 | — |
| [MD-05](../work/specs/MD-05.md) | Read TXT and Markdown | 2 | MD-01, PL-11 | — |
| [MD-06](../work/specs/MD-06.md) | Read DOCX and EPUB | 2 | MD-01, PL-11 | — |

### Catalog (CT, 18)

| Module | What | Wave | Depends on | Maths |
|---|---|---|---|---|
| [CT-01](../work/specs/CT-01.md) | Catalog base for Release 1: split, tables, facades, API types | 1 | PL-01, PL-11 | — |
| [CT-02](../work/specs/CT-02.md) | Story counters and hot sums | 2 | CT-01 | §7, §10 |
| [CT-03](../work/specs/CT-03.md) | Genres and popular tags | 2 | CT-01 | — |
| [CT-04](../work/specs/CT-04.md) | Story list with filters and sorting | 2 | CT-01 | — |
| [CT-05](../work/specs/CT-05.md) | Story page data: details, chapter list, thread | 2 | CT-01 | — |
| [CT-06](../work/specs/CT-06.md) | Become an author; author page | 2 | CT-01, PL-07 | — |
| [CT-07](../work/specs/CT-07.md) | Studio: create, change and delete a story | 3 | CT-01, CT-03, PL-06, PL-07 | — |
| [CT-08](../work/specs/CT-08.md) | Submit a story and its review state | 3 | CT-01, CT-02, PL-07, GV-01 | — |
| [CT-09](../work/specs/CT-09.md) | Studio: chapter list, new chapter, order, delete | 2 | CT-01, PL-07 | — |
| [CT-10](../work/specs/CT-10.md) | Drafts: autosave without losing text | 2 | CT-01, PL-07 | §12 |
| [CT-11](../work/specs/CT-11.md) | Publish a chapter, update a published one | 3 | CT-02, CT-10, CT-12, PL-04 | — |
| [CT-12](../work/specs/CT-12.md) | Keep paragraph ids after an edit | 2 | CT-01 | §13 |
| [CT-13](../work/specs/CT-13.md) | Milestones of a story | 2 | CT-01, PL-07 | — |
| [CT-14](../work/specs/CT-14.md) | Hide, restore, take down | 2 | CT-01, PL-04 | §14 |
| [CT-15](../work/specs/CT-15.md) | Refresh pages: all kinds, twice | 2 | CT-01, PL-04 | §14 |
| [CT-16](../work/specs/CT-16.md) | Search inside the catalog | 2 | CT-01 | §11 |
| [CT-17](../work/specs/CT-17.md) | Import a file into chapters | 3 | CT-09, MD-05, MD-06 | — |
| [CT-18](../work/specs/CT-18.md) | Export a story | 2 | CT-01, PL-04, PL-07 | — |

### Library (LB, 5)

| Module | What | Wave | Depends on | Maths |
|---|---|---|---|---|
| [LB-01](../work/specs/LB-01.md) | Library base: tables, facades, API types | 2 | PL-01, CT-01 | — |
| [LB-02](../work/specs/LB-02.md) | Reading progress and read chapters | 3 | LB-01, PL-07 | §17 |
| [LB-03](../work/specs/LB-03.md) | Bookshelf | 3 | LB-01, PL-07 | §17 |
| [LB-04](../work/specs/LB-04.md) | One personal call per story page | 4 | LB-01, CM-01, PL-07 | — |
| [LB-05](../work/specs/LB-05.md) | Bookmarks | 3 | LB-01, PL-07 | — |

### Community (CM, 7)

| Module | What | Wave | Depends on | Maths |
|---|---|---|---|---|
| [CM-01](../work/specs/CM-01.md) | Community base: tables, facades, API types | 3 | PL-01, CT-01, GV-01 | — |
| [CM-02](../work/specs/CM-02.md) | Write, change and delete comments | 4 | CM-01, PL-06, PL-07 | §7 |
| [CM-03](../work/specs/CM-03.md) | Read comments and counts | 4 | CM-01 | — |
| [CM-04](../work/specs/CM-04.md) | Hide and restore comments | 4 | CM-01, PL-07, GV-01 | — |
| [CM-05](../work/specs/CM-05.md) | Ratings | 4 | CM-01, PL-07 | §7 |
| [CM-06](../work/specs/CM-06.md) | Follow stories and authors | 4 | CM-01, PL-07 | §7 |
| [CM-07](../work/specs/CM-07.md) | Studio: comments on my stories | 4 | CM-01, PL-07 | — |

### Statistics (ST, 6)

| Module | What | Wave | Depends on | Maths |
|---|---|---|---|---|
| [ST-01](../work/specs/ST-01.md) | Statistics base for Release 1 | 4 | PL-01, CT-01, LB-01, CM-01 | — |
| [ST-02](../work/specs/ST-02.md) | Trusted reads | 5 | ST-01, LB-02, PL-03 | §8 |
| [ST-03](../work/specs/ST-03.md) | Counts from comments, follows and ratings | 5 | ST-01, CT-02, PL-06 | §4, §7 |
| [ST-04](../work/specs/ST-04.md) | Readers online and samples | 5 | ST-01, PL-03 | §18 |
| [ST-05](../work/specs/ST-05.md) | Studio statistics and reader heat | 5 | ST-01, PL-07 | — |
| [ST-06](../work/specs/ST-06.md) | Unusual traffic | 6 | ST-02 | §9 |

### Rankings and search (DS, 4)

| Module | What | Wave | Depends on | Maths |
|---|---|---|---|---|
| [DS-01](../work/specs/DS-01.md) | Discovery base: tables and API types | 2 | PL-01, CT-01 | — |
| [DS-02](../work/specs/DS-02.md) | Rankings with movement | 6 | DS-01, CT-02, ST-02, PL-04 | §10 |
| [DS-03](../work/specs/DS-03.md) | Search endpoint | 3 | DS-01, CT-16, PL-03 | §11 |
| [DS-04](../work/specs/DS-04.md) | Suggestions while typing | 3 | DS-01, CT-16, PL-03 | §11 |

### Notifications (NT, 4)

| Module | What | Wave | Depends on | Maths |
|---|---|---|---|---|
| [NT-01](../work/specs/NT-01.md) | Notification base: tables and API types | 3 | PL-01, ID-01 | — |
| [NT-02](../work/specs/NT-02.md) | Tell followers about new chapters | 4 | NT-01, CM-01, CT-01, PL-04 | §15 |
| [NT-03](../work/specs/NT-03.md) | Read notifications | 4 | NT-01, PL-07 | — |
| [NT-04](../work/specs/NT-04.md) | Tell authors about decisions | 5 | NT-01, MO-01 | — |

### Moderation (MO, 6)

| Module | What | Wave | Depends on | Maths |
|---|---|---|---|---|
| [MO-01](../work/specs/MO-01.md) | Moderation base: cases and their order | 4 | PL-01, CT-01, CM-01, GV-01 | §16 |
| [MO-02](../work/specs/MO-02.md) | Reports and copyright form | 5 | MO-01, PL-07, PL-09 | — |
| [MO-03](../work/specs/MO-03.md) | The queue: list, details, claim | 5 | MO-01, PL-07 | §16 |
| [MO-04](../work/specs/MO-04.md) | Decide a case | 6 | MO-03, CT-08, CT-14, CM-04 | — |
| [MO-05](../work/specs/MO-05.md) | Sanctions and legal takedown | 5 | MO-01, ID-09, CT-14, PL-07 | — |
| [MO-06](../work/specs/MO-06.md) | Cases that open by themselves | 5 | MO-01, CT-08 | — |

### Control room (CO, 2)

| Module | What | Wave | Depends on | Maths |
|---|---|---|---|---|
| [CO-01](../work/specs/CO-01.md) | Control room: numbers and 24-hour chart | 5 | ST-01, MO-01, GV-01, PL-07 | — |
| [CO-02](../work/specs/CO-02.md) | Control room: activity | 6 | CO-01 | — |

### Frontend base (FE, 6)

| Module | What | Wave | Depends on | Maths |
|---|---|---|---|---|
| [FE-01](../work/specs/FE-01.md) | Ground: folders, libraries, test server | 0 | IC-3 | — |
| [FE-02](../work/specs/FE-02.md) | Basic components | 1 | FE-01 | — |
| [FE-03](../work/specs/FE-03.md) | Header, navigation, footer, banner | 4 | FE-02, GV-01, NT-01 | — |
| [FE-04](../work/specs/FE-04.md) | Session in the browser: me, CSRF, wishes | 3 | FE-01, ID-01 | §2 |
| [FE-05](../work/specs/FE-05.md) | Covers, story cards and lists | 2 | FE-01, CT-01 | — |
| [FE-06](../work/specs/FE-06.md) | Chart and table | 2 | FE-02 | — |

### Pages (UI, 32)

| Module | What | Wave | Depends on | Maths |
|---|---|---|---|---|
| [UI-01](../work/specs/UI-01.md) | Home page | 5 | FE-03, FE-05, DS-01, CT-01, LB-01 | — |
| [UI-02](../work/specs/UI-02.md) | Story page | 5 | FE-03, FE-04, FE-05, CT-01, LB-01 | — |
| [UI-03](../work/specs/UI-03.md) | Genre stars and browsing | 5 | FE-03, FE-05, CT-01 | §20 |
| [UI-04](../work/specs/UI-04.md) | Search | 5 | FE-03, FE-05, DS-01 | — |
| [UI-05](../work/specs/UI-05.md) | Rankings page | 5 | FE-03, FE-05, DS-01 | — |
| [UI-06](../work/specs/UI-06.md) | Story thread | 6 | UI-02 | §20 |
| [UI-07](../work/specs/UI-07.md) | Shelf, follow, rate | 6 | UI-02, CM-01 | §2 |
| [UI-08](../work/specs/UI-08.md) | Reader: display settings | 2 | FE-02 | — |
| [UI-09](../work/specs/UI-09.md) | Reader: bars, chapter list, next chapter | 3 | UI-08, CT-01 | — |
| [UI-10](../work/specs/UI-10.md) | Reader: progress, thread, read signals | 5 | UI-08, LB-01, ST-01 | §8, §17 |
| [UI-11](../work/specs/UI-11.md) | Reader: paragraph comments | 5 | UI-12, UI-08, CM-01 | — |
| [UI-12](../work/specs/UI-12.md) | Comments | 4 | FE-02, FE-04, CM-01 | — |
| [UI-13](../work/specs/UI-13.md) | Bookshelf | 5 | FE-03, FE-04, FE-05, LB-01 | — |
| [UI-14](../work/specs/UI-14.md) | Author page | 5 | FE-03, FE-05, CT-01, CM-01 | — |
| [UI-15](../work/specs/UI-15.md) | Register, log in, confirm | 4 | FE-02, FE-04, ID-01 | — |
| [UI-16](../work/specs/UI-16.md) | New password; account page | 4 | FE-02, FE-04, ID-01 | — |
| [UI-17](../work/specs/UI-17.md) | Two-factor setup; delete account | 5 | UI-16 | — |
| [UI-18](../work/specs/UI-18.md) | Notifications | 5 | FE-03, FE-04, NT-01 | — |
| [UI-19](../work/specs/UI-19.md) | Legal pages and copyright form | 5 | FE-02, FE-03, MO-01 | — |
| [UI-20](../work/specs/UI-20.md) | Studio: frame, my stories, story form | 5 | FE-02, FE-03, FE-04, CT-01 | — |
| [UI-21](../work/specs/UI-21.md) | Studio: cover upload | 4 | FE-02, FE-04, MD-01 | §19 |
| [UI-22](../work/specs/UI-22.md) | Studio: chapters | 4 | FE-02, FE-04, CT-01 | — |
| [UI-23](../work/specs/UI-23.md) | Studio: milestones | 4 | FE-02, FE-04, CT-01 | — |
| [UI-24](../work/specs/UI-24.md) | Studio: statistics | 5 | FE-04, FE-06, ST-01 | — |
| [UI-25](../work/specs/UI-25.md) | Studio: comments | 5 | UI-12 | — |
| [UI-26](../work/specs/UI-26.md) | Studio: editor with autosave | 4 | FE-02, FE-04, CT-01, PL-11 | §2, §12 |
| [UI-27](../work/specs/UI-27.md) | Studio: publish | 5 | UI-26 | — |
| [UI-28](../work/specs/UI-28.md) | Moderation queue | 5 | FE-02, FE-03, FE-04, MO-01 | — |
| [UI-29](../work/specs/UI-29.md) | Control room | 6 | FE-03, FE-04, FE-06, CO-01 | — |
| [UI-30](../work/specs/UI-30.md) | Studio: import and export | 5 | UI-22, CT-17, CT-18 | — |
| [UI-31](../work/specs/UI-31.md) | Admin: users | 5 | FE-03, FE-04, FE-06, ID-01, MO-01 | — |
| [UI-32](../work/specs/UI-32.md) | Admin: settings, flags, banner, audit | 6 | FE-03, UI-31, GV-01 | — |

### Operations (OP, 7)

| Module | What | Wave | Depends on | Maths |
|---|---|---|---|---|
| [OP-01](../work/specs/OP-01.md) | Production: own user, separate database network | 0 | M0-22 | — |
| [OP-02](../work/specs/OP-02.md) | Backups away from the machine, with a restore test | 0 | M0-22 | — |
| [OP-03](../work/specs/OP-03.md) | Alerts | 2 | PL-02, PL-04, PL-09 | §21 |
| [OP-04](../work/specs/OP-04.md) | One page cache for guests and members | 5 | FE-03 | — |
| [OP-05](../work/specs/OP-05.md) | Watch from outside; full nightly checks | 3 | OP-03 | — |
| [OP-06](../work/specs/OP-06.md) | CDN purge and domain | 3 | PL-02, CT-15 | — |
| [OP-07](../work/specs/OP-07.md) | Limits at the door: login and made-up addresses | 6 | OP-04 | — |

### Checkpoints (IC, 3)

| Module | What | Wave | Depends on | Maths |
|---|---|---|---|---|
| [IC-5](../work/specs/IC-5.md) | Checkpoint: accounts | 7 | 20 modules, see the spec | — |
| [IC-6](../work/specs/IC-6.md) | Checkpoint: write, review, read, talk | 7 | 38 modules, see the spec | — |
| [IC-7](../work/specs/IC-7.md) | Checkpoint: numbers and rankings | 7 | 23 modules, see the spec | — |

### Load test (LT, 1)

| Module | What | Wave | Depends on | Maths |
|---|---|---|---|---|
| [LT-01](../work/specs/LT-01.md) | Load test and exit check of Release 1 | 8 | IC-5, IC-6, IC-7, OP-05, OP-06, CT-17, CT-18, UI-30 | — |

## 6. What is still open

**Needed from the owner**

| What | For | At the latest |
|---|---|---|
| storage outside this machine (R2 bucket) for backups | OP-02 | before accounts open (IC-5) |
| a mail service and a sender address | PL-08 on the real site | before accounts open |
| approval of terms, privacy and copyright texts | UI-19 | before accounts open |
| own domain and Cloudflare account | OP-06 | before LT-01 with 1,000 readers |
| go-ahead for each change on the server | OP-01, OP-04, OP-07, LT-01 | when the module is merged |

**Not proven yet**
- Search under 30 ms with 50,000 stories (CT-16 measures it; the alternative is a smaller candidate set).
- The list of known migrations as a compile-time constant (PL-01; the alternative is a changed M0-05a pack).
- That the HTML is equal for guests and members (FE-03 proves it, OP-04 depends on it).
- All simulations use invented data. After the first weeks, L = 10 (§8) and the limits of §9 must be compared with real reads.

**Known risks**
- CT-01 is the largest base module, and 81 modules wait for it. If its pack becomes too large, it is split into tables with reading and tables with Studio.
- On a small site one address range can still reach the top 10 (ALGORITHMS-R1 §8). In the first months a person should look at the rankings.
