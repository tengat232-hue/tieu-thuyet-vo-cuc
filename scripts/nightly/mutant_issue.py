#!/usr/bin/env python3
"""One issue for the mutants that survive the nightly run (OP-02).

Reads `<folder>/mutants-<0-7>/mutants.out/missed.txt` and keeps one open
issue, label `nightly-mutants`: created when something survives, updated
with the list of this night, closed when nothing survives. A closed one
is not opened again.

A part without `missed.txt` is missing: it proves nothing about the files
that belong to it, the script ends with 1, and the issue keeps the
survivors that stood in it before and whose file belongs to a missing
part. A whole night counts alone. When `gh` fails, the script ends with
1 and changes nothing.
"""

import hashlib
import json
import re
import subprocess
import sys
from pathlib import Path

LABEL = "nightly-mutants"
TITLE = "Nightly: surviving mutants"
LONGEST = 65_536
MUTANT = re.compile(r"^.+:\d+:\d+: .+$")


def part_of(line: str) -> int:
    name = line.split(":")[0]
    return int(hashlib.sha256(name.encode()).hexdigest(), 16) % 8


def gh(*args: str, body: str | None = None) -> subprocess.CompletedProcess:
    return subprocess.run(
        ["gh", *args], input=body, capture_output=True, text=True, timeout=120
    )


def body_of(survivors: list[str], missing: list[int]) -> str:
    lines = [f"{len(survivors)} surviving mutant(s) from the nightly run.", ""]
    if missing:
        lines += [f"Missing parts: {', '.join(str(part) for part in missing)}", ""]
    text = "\n".join(lines)
    for survivor in survivors:
        # The final newline added below counts too: GitHub takes 65,536.
        if len(text) + 1 + len(survivor) + 1 > LONGEST:
            break
        text += "\n" + survivor
    return text + "\n"


def main() -> int:
    if len(sys.argv) != 2:
        return 2
    folder = Path(sys.argv[1])
    survivors: list[str] = []
    missing: list[int] = []
    for part in range(8):
        missed = folder / f"mutants-{part}" / "mutants.out" / "missed.txt"
        if not missed.is_file():
            missing.append(part)
            continue
        for line in missed.read_text().splitlines():
            line = line.strip()
            if line and line not in survivors:
                survivors.append(line)

    listed = gh(
        "issue", "list", "--label", LABEL, "--state", "open",
        "--json", "number,title,body", "--limit", "100",
    )
    if listed.returncode != 0:
        print(listed.stderr, file=sys.stderr)
        return 1
    issues = json.loads(listed.stdout or "[]")
    issue = issues[0] if issues else None

    if missing and issue is not None:
        # What stood in the issue before and belongs to a missing part
        # stays: that part proved nothing about its files.
        for line in (issue.get("body") or "").splitlines():
            line = line.strip()
            if MUTANT.match(line) and part_of(line) in missing and line not in survivors:
                survivors.append(line)

    if not survivors and not missing:
        if issue is not None:
            closed = gh("issue", "close", str(issue["number"]))
            if closed.returncode != 0:
                print(closed.stderr, file=sys.stderr)
                return 1
        return 0

    body = body_of(survivors, missing)
    if issue is not None:
        edited = gh(
            "issue", "edit", str(issue["number"]),
            "--title", TITLE, "--body-file", "-", body=body,
        )
        if edited.returncode != 0:
            print(edited.stderr, file=sys.stderr)
            return 1
    else:
        gh("label", "create", LABEL, "--force")
        created = gh(
            "issue", "create", "--title", TITLE, "--label", LABEL,
            "--body-file", "-", body=body,
        )
        if created.returncode != 0:
            print(created.stderr, file=sys.stderr)
            return 1
    return 1 if missing else 0


if __name__ == "__main__":
    sys.exit(main())
