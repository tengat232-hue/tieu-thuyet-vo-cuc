# Done modules

Finished modules are recorded **one file per module** in [`work/done/`](done/), so no two pull requests edit the same line. Each file `work/done/<ID>.md` holds one line:

`<ID> | <title> | PR #<n> | reports/<ID>.md | provides: <one-line summary of the interface>`

The module's own PR adds that file; merging the PR is what marks the module done. To see every status at once, run `python3 scripts/board.py`.

Agents do **not** read all of these files. Open only the files of your dependencies, then read only the **Interface** section of their reports.
