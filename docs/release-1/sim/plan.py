#!/usr/bin/env python3
"""Checks the Release 1 plan against itself: python3 docs/release-1/sim/plan.py

- every dependency exists and there is no circle;
- two modules that may be built at the same time never own the same file; a line marked
  "(only …)" in a File scope is a visit of the named lines, not ownership;
- IC-5 checks every module except MD-02, which may move to a later release;
- number of rounds for k coders, if every module took the same time.
"""
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
board = (ROOT / "work/BOARD.md").read_text(encoding="utf-8")
ROW = re.compile(r"^\| ([A-Z]+\d*-\d+[a-z]?) \| [^|]+ \| \w+ \| ([^|]+) \|", re.M)
deps = {m[1]: [d.strip() for d in m[2].split(",") if d.strip() != "—"] for m in ROW.finditer(board)}
R1 = re.compile(r"(PL|CN|ID|MD|CT|LB|CM|ST|NT|MO|FE|UI|OP)-\d|IC-5$")
mods = {i for i in deps if R1.match(i)}
# Generated files: the contract modules add to them, and conflicts are solved by generating again.
SHARED = ("backend/openapi.json", "frontend/src/lib/api/schema.ts", "backend/Cargo.lock",
          "backend/contracts/events/**", "frontend/src/i18n/errors/platform.ts")
bad = [f"{i}: unknown dependency {d}" for i in mods for d in deps[i] if d not in deps]

wave, anc = {}, {}


def visit(i, stack=()):
    if i in stack:
        sys.exit("circle: " + " > ".join((*stack, i)))
    if i not in anc:
        inner = [d for d in deps.get(i, []) if d in mods]
        for d in inner:
            visit(d, (*stack, i))
        anc[i] = set(inner).union(*(anc[d] for d in inner))
        wave[i] = 1 + max((wave[d] for d in inner), default=-1)


for i in mods:
    visit(i)

owned = []
for i in sorted(mods):
    text = (ROOT / f"work/specs/{i}.md").read_text(encoding="utf-8").split("\n## File scope", 1)[1].split("\n## ", 1)[0]
    for line in re.findall(r"^- (`.+)$", text, re.M):
        if "(only " not in line:
            owned += [(p, i) for p in re.findall(r"`([^`]+)`", line.split(" (")[0]) if p not in SHARED]
for n, (p, i) in enumerate(owned):
    for q, j in owned[n + 1:]:
        if i == j or i in anc[j] or j in anc[i]:
            continue
        if p == q or (p.endswith("**") and q.startswith(p[:-2])) or (q.endswith("**") and p.startswith(q[:-2])):
            bad.append(f"{i} and {j} both own {p} / {q}")
bad += [f"{i}: not checked by IC-5" for i in sorted(mods - anc["IC-5"] - {"IC-5", "MD-02"})]

users = {i: [j for j in mods if i in deps[j]] for i in mods}
height = {}


def tail(i):
    if i not in height:
        height[i] = 1 + max((tail(j) for j in users[i]), default=0)
    return height[i]


def rounds(k):
    done, n = set(), 0
    while len(done) < len(mods):
        ready = [i for i in mods - done if anc[i] <= done]
        done |= set(sorted(ready, key=lambda i: (-tail(i), i))[:k])
        n += 1
    return n


print(f"{len(mods)} modules, waves:", {w: list(wave.values()).count(w) for w in sorted(set(wave.values()))})
print("rounds:", {k: rounds(k) for k in (1, 3, 5, 8, 10, len(mods))})
print("\n".join(bad) if bad else "plan ok")
sys.exit(bool(bad))
