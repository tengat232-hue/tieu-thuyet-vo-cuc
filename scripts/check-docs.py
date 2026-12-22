#!/usr/bin/env python3
"""Docs checks run by CI: relative links resolve; board dependencies match each spec."""
import glob, os, re, sys

def broken_links():
    files = ["README.md", "AGENTS.md"] + glob.glob("docs/**/*.md", recursive=True) \
        + glob.glob("reports/*.md") + glob.glob("work/**/*.md", recursive=True) \
        + glob.glob("deploy/**/*.md", recursive=True)
    out = []
    for f in files:
        for link in re.findall(r"\]\(([^)#\s]+)", open(f, encoding="utf-8").read()):
            if link.startswith(("http://", "https://", "mailto:")):
                continue
            if not os.path.exists(os.path.normpath(os.path.join(os.path.dirname(f), link))):
                out.append(f"{f}: {link}")
    return out

def board_mismatches():
    board = open("work/BOARD.md", encoding="utf-8").read()
    rows = {m.group(1): sorted(x.strip() for x in m.group(2).split(",") if x.strip() not in ("—", ""))
            for m in re.finditer(r"^\| ((?:M0|IC)-\d+[a-z]?) \| [^|]+ \| \w+ \| ([^|]+) \|", board, re.M)}
    out = []
    for f in glob.glob("work/specs/*.md"):
        mid = os.path.basename(f)[:-3]
        m = re.search(r"- Depends on: (.*)", open(f, encoding="utf-8").read())
        if not m:
            continue
        deps = sorted(x.strip() for x in m.group(1).split(",") if x.strip() not in ("—", ""))
        if mid in rows and deps != rows[mid]:
            out.append(f"{mid}: spec {deps} != board {rows[mid]}")
    return out

def done_files():
    out = []
    for f in glob.glob("work/done/*.md"):
        mid = os.path.basename(f)[:-3]
        lines = [l for l in open(f, encoding="utf-8").read().splitlines() if l.strip()]
        if len(lines) != 1 or not re.match(rf"^{re.escape(mid)} \| .+ \| PR #\d+ \| reports/{re.escape(mid)}\.md \| provides: .+", lines[0]):
            out.append(f"{f}: must be one line '<ID> | <title> | PR #<n> | reports/<ID>.md | provides: ...'")
        if not os.path.exists(f"reports/{mid}.md"):
            out.append(f"{f}: reports/{mid}.md does not exist")
    return out

problems = broken_links() + board_mismatches() + done_files()
for p in problems:
    print("FAIL", p)
print("docs ok" if not problems else f"{len(problems)} problem(s)")
sys.exit(1 if problems else 0)
