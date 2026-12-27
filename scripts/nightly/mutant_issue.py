#!/usr/bin/env python3
"""One issue for every mutant that survived the night."""
import hashlib
import json
import re
import subprocess
import sys
from pathlib import Path

LABEL, TITLE, PARTS, LONGEST = "nightly-mutants", "Nightly: surviving mutants", 8, 65_000


def gh(*args, text=None):
    run = subprocess.run(["gh", *args], input=text, capture_output=True, text=True)
    if run.returncode != 0:
        sys.exit(f"gh {args[0]} {args[1]}: {run.stderr.strip()}")
    return run.stdout


def name(line):
    return re.sub(r":\d+:\d+:", ":", line, count=1)


def home(line):
    return str(int(hashlib.sha256(line.split(":")[0].encode()).hexdigest(), 16) % PARTS)


def main():
    survivors, missing = {}, []
    for part in range(PARTS):
        file = Path(sys.argv[1]) / f"mutants-{part}" / "mutants.out" / "missed.txt"
        if file.is_file():
            survivors.update((name(line), line) for line in file.read_text().splitlines() if line)
        else:
            missing.append(str(part))
    listing = gh("issue", "list", "--label", LABEL, "--state", "open", "--limit", "1", "--json", "number,body")
    issue = next(iter(json.loads(listing)), None)
    if missing and issue:
        for line in re.findall(r"^    (.+)$", issue["body"], re.M):
            if home(line) in missing:
                survivors.setdefault(name(line), line)
    if survivors or missing:
        body = f"{len(survivors)} mutants survived.\n"
        if missing:
            body += f"Missing parts: {', '.join(missing)}\n"
        body += "\n"
        for line in survivors.values():
            if len(body) + len(line) + 5 > LONGEST:
                break
            body += f"    {line}\n"
        if issue:
            gh("issue", "edit", str(issue["number"]), "--body-file", "-", text=body)
        else:
            gh("label", "create", LABEL, "--force")
            gh("issue", "create", "--title", TITLE, "--label", LABEL, "--body-file", "-", text=body)
    elif issue:
        gh("issue", "close", str(issue["number"]))
    sys.exit(1 if missing else 0)


main()
