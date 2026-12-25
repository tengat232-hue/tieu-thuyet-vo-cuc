# Release 1: handing a module to another AI

For the owner. One AI, one module, one session. Copy a text below, replace `<ID>`, and paste it into a new session of any AI that can use git and GitHub. The rest is in the repository.

## 1. What to start now

`python3 scripts/board.py` always shows the present state. `READY` needs a **coder**, `TESTS` needs a **test author** first.

| Step | Coder on | Test author on | Can run at the same time |
|---|---|---|---|
| now | PL-01, FE-01 | CN-01, PL-02, PL-03, OP-01 | all six |
| after PL-01 | CN-01, PL-02, PL-03 | CN-02, ID-01, MD-01, OP-02 | 7 |
| after CN-01 | CN-02, then ID-01, MD-01, OP-02 as their dependencies merge | CN-03, CT-01, CT-04, ID-02, ID-03 | up to 8 |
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

These have no approved design yet: rankings, search, author page, notifications, account pages, legal pages, moderation queue. Each needs one **before** its module starts.

```text
You are a designer for the public GitHub repository tengat232-hue/tieu-thuyet-vo-cuc. Your one screen is <screen>. You make a prototype, not product code.
Read docs/DESIGN-DIRECTION.md, docs/frontend/01-TOKENS.md, docs/frontend/02-COMPONENTS.md, the section of the screen in docs/frontend/03-SCREENS.md, and look at the approved prototypes homepage-p-vong-vo-cuc.html and story-detail.html in prototypes/.
Make prototypes/<screen>.html: one file, no library from outside, Vietnamese text, for 390 px and 1440 px, in the themes Giấy, Vàng and Đêm, with the states full, empty, loading and error. Same colours, type and spacing as the approved ones. Do not imitate another site.
Open a pull request with pictures of both sizes. The owner decides.
```

## 6. What the owner checks before a merge

1. CI is green on the last commit, and the check "test-integrity guard" too.
2. The reviewer (§4, another session) wrote PASS for **that** commit.
3. For a page: you have looked at the pictures and like them.
4. Changes on the server or the test machine are never part of a module. They come with their own commands and need their own yes.
