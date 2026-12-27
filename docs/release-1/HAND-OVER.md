# Release 1: handing a module to another AI

For the owner. One AI, one module, one session. Copy a text below, replace `<ID>`, and paste it into a new session of any AI that can use git and GitHub. The rest is in the repository.

## 1. What to start now

`python3 scripts/board.py` always shows the present state. `READY` needs a **coder**, `TESTS` needs a **test author** first.

| Step | Coder on | Test author on | Can run at the same time |
|---|---|---|---|
| now (PL-01 and FE-01 are done) | CN-01, PL-02, PL-03, OP-01 | OP-02, OP-04; CN-02, ID-01 and MD-01 as soon as CN-01 is done, because their proof needs its code | 6 |
| after CN-01 | CN-02, then ID-01, MD-01, OP-02, OP-04 as their dependencies merge | CN-03, CT-01, CT-04, ID-02, ID-03 | up to 8 |
| after CN-02 | CN-03, CT-01, CT-04, ID-02, ID-03 | the modules of wave 4 | up to 8 |
| after CN-03 | wave 4, FE-02 first: nine page modules wait for it | wave 5 | 5 to 8 |
| then | waves 5, 6, 7 of [RELEASE-1.md](../RELEASE-1.md) §2 | one wave ahead | 5 to 8 |

- **A test author never codes the same module.** Use another session, or better another AI.
- To save tokens: let one coder work on the path PL-01 → CN-01 → CN-02 → CN-03 → FE-02. Everything else waits for it, so more coders do not help much before CN-03.
- To see something beautiful early: FE-01, and at the same time the prototypes of §5.

## 2. Text for a coder

```text
You are a coder for the public GitHub repository tengat232-hue/tieu-thuyet-vo-cuc. Your one module is <ID>.
Clone the repository into a new folder. Read AGENTS.md completely and follow it exactly, then work/specs/<ID>.md, the files its Context pack names, and acceptance/packs/<ID>/. Read nothing else.
Check that every dependency has a file in work/done/ and that no branch module/<id>-* exists. Then claim the module (AGENTS.md §4).
Install the acceptance pack, commit it unchanged, show that it fails, then write the code.
Never change, skip or weaken a test. If a test or the spec looks wrong, or something is missing: leave the pull request as a draft, write a comment that begins with "BLOCKED:" and says exactly what, and stop.
If your machine cannot build, use GitHub CI: push small commits and read the logs.
Finish with reports/<ID>.md and work/done/<ID>.md, mark the pull request as ready when CI is green on the last commit, and stop. Do not merge, do not deploy, do not start another module.
No secrets, addresses, machine names or personal data in files, commits, logs or comments.
```

## 3. Text for a test author

```text
You are a test author for the public GitHub repository tengat232-hue/tieu-thuyet-vo-cuc. Your one module is <ID>. You write its acceptance pack, not its code.
Clone the repository into a new folder. Read AGENTS.md, docs/TEST-AUTHOR-GUIDE.md, docs/release-1/tests/README.md, only the section of <ID> in the file that its table names, work/specs/<ID>.md, and the parts of docs/ALGORITHMS-R1.md that the spec cites.
Write every test with exactly the name of the spec. Each must contain all assertions of its row under "Must hold", with the values under "Setup and steps".
Prove the pack on a branch verify/<id>-…: red without the module, green with your throwaway reference, and red again for each fault of the column "Plant". List the faults and results in the pull request. Delete that branch afterwards.
Write into "Pinned by the acceptance pack" of the spec whatever the tests decide beyond the spec.
Open the real pull request from test/<id>-pack: only the pack and the spec. If the design contradicts the spec, comment "BLOCKED:" with both sentences and stop.
Do not merge, and never code this module.
```

## 4. Text for a reviewer

```text
You are a reviewer for the public GitHub repository tengat232-hue/tieu-thuyet-vo-cuc. Review pull request <number>. You did not write it. Change nothing.
Read AGENTS.md §5, the spec of the module, its report, and the diff. Follow work/templates/VERIFY.md.
Check with your own eyes: every acceptance criterion has a test or a named reason; the pack is unchanged; only files of the File scope changed; CI is green on the last commit; no secret in the diff; wrong input, missing rights and two requests at once are handled.
Try to find one input that breaks it.
Answer in one comment: PASS or FAIL, the commit, the problems with file and line (worst first), and what you did not check.
```

## 5. Text for a prototype of a missing screen

Seven screens have no approved design yet. Each needs one **before** its module starts, and each already has a brief in [06-NEW-SCREENS.md](../frontend/06-NEW-SCREENS.md). Replace `<n>` and `<file>`:

| `<n>` | `<file>` | Screen | Needed before |
|---|---|---|---|
| 2 | `rankings.html` | Rankings | UI-01 |
| 3 | `search.html` | Search | UI-02 |
| 4 | `author.html` | Author page | UI-03 |
| 5 | `notifications.html` | Notifications | UI-06 |
| 6 | `account.html` | Register, log in, account | UI-07 |
| 7 | `legal.html` | Legal and error pages | UI-07 |
| 8 | `moderation.html` | Moderation queue | UI-10 |

```text
You are a designer for the public GitHub repository tengat232-hue/tieu-thuyet-vo-cuc. You make one prototype, prototypes/<file>, not product code.
Clone the repository into a new folder. Read docs/frontend/06-NEW-SCREENS.md §1 and §<n>, the table "Colours" in work/specs/FE-01.md, docs/frontend/05-COPY-AND-STATES.md, and look at the approved prototypes/story-detail.html (and prototypes/admin.html for §8) for the common look. Read nothing else.
Make one HTML file without any library from outside. Fonts: only the three of §1, loaded from Google Fonts (in the prototype only). Build the one idea of the section well and keep everything else quiet. Do not add a second effect, do not invent data, do not imitate another site.
Show all states of §1 and of the section through the small bar at the bottom.
Check it yourself at 320, 390 and 1440 px, with the keyboard only, with reduced motion and with script switched off. Correct what you find.
Open a pull request from design/<file name without .html> that contains only this file. Put pictures at 390 and 1440 px and a list of what differs from the brief into the pull request. The owner decides; do not merge.
```

## 6. What the owner checks before a merge

1. CI is green on the last commit, and the check "test-integrity guard" too.
2. The reviewer (§4, another session) wrote PASS for **that** commit.
3. For a page: you have looked at the pictures and like them.
4. Changes on the server or the test machine are never part of a module. They come with their own commands and need their own yes.
