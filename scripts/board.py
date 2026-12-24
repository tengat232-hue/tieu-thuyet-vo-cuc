#!/usr/bin/env python3
"""Live module status, computed from files on the branch you run it on.

Nobody edits a status by hand, so no two pull requests ever change the same
status line (that was the main source of merge conflicts):

  DONE    work/done/<ID>.md exists (added by the module's own PR)
  READY   acceptance/packs/<ID>/pack.json exists (added by the test author's PR)
  TESTS   spec exists, no pack yet
  TODO    no spec yet

  python3 scripts/board.py            table of every module on work/BOARD.md
  python3 scripts/board.py --next     first module a coder may claim now
  python3 scripts/board.py --remote   also mark claimed modules (git ls-remote)
"""
from __future__ import annotations

import argparse
import re
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
ROW = re.compile(r"^\| ([A-Z]+\d*-\d+[a-z]?) \| ([^|]+) \| (\w+) \| ([^|]+) \| ([^|]*) \|", re.M)


def modules() -> list[dict]:
    board = (ROOT / "work" / "BOARD.md").read_text(encoding="utf-8")
    out = []
    for m in ROW.finditer(board):
        deps = [d.strip() for d in m.group(4).split(",") if d.strip() not in ("—", "-", "")]
        out.append({"id": m.group(1), "title": m.group(2).strip(), "layer": m.group(3),
                    "deps": deps, "note": m.group(5).strip()})
    return out


def is_done(mid: str) -> bool:
    return (ROOT / "work" / "done" / f"{mid}.md").is_file()


def status(mid: str) -> str:
    if is_done(mid):
        return "DONE"
    if (ROOT / "acceptance" / "packs" / mid / "pack.json").is_file():
        return "READY"
    if (ROOT / "work" / "specs" / f"{mid}.md").is_file():
        return "TESTS"
    return "TODO"


def claimed() -> set[str]:
    out = subprocess.run(["git", "ls-remote", "--heads", "origin", "module/*"], cwd=ROOT,
                         text=True, capture_output=True).stdout
    return {m.group(1).upper() + m.group(2) for m in re.finditer(r"refs/heads/module/([a-z]+\d*-\d+)([a-z]?)(?=-|$)", out, re.M)}


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--next", action="store_true")
    ap.add_argument("--remote", action="store_true")
    a = ap.parse_args()
    taken = claimed() if (a.remote or a.next) else set()
    rows = []
    for m in modules():
        st = status(m["id"])
        deps_ok = all(is_done(d) for d in m["deps"])
        if st == "READY" and m["id"] in taken:
            st = "CLAIMED"
        rows.append((m, st, deps_ok))
    if a.next:
        for m, st, deps_ok in rows:
            if st == "READY" and deps_ok and "go-ahead" not in m["note"]:
                print(m["id"], m["title"])
                return
        print("nothing available")
        return
    for m, st, deps_ok in rows:
        waiting = [d for d in m["deps"] if not is_done(d)]
        dep = "deps done" if deps_ok else "waits for " + ", ".join(waiting)
        print(f"{m['id']:<6} {st:<8} {dep:<34} {m['title']}" + (f"  [{m['note']}]" if m["note"] not in ("", "—") else ""))


if __name__ == "__main__":
    main()
