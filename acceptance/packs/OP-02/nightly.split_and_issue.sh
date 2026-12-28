#!/usr/bin/env bash
# Acceptance test for OP-02, the nightly run: the split into 8 parts, one issue for
# what survives, and the workflow itself. PROTECTED (ADR-048).
# Needs only python3 and git; `gh` is replaced by a stand-in, nothing is sent.
set -euo pipefail
cd "$(dirname "$0")/../.."
python3 -I - <<'PY'
import hashlib, json, os, random, re, subprocess, sys, tempfile
from pathlib import Path

PART, ISSUE = "scripts/nightly/part.py", "scripts/nightly/mutant_issue.py"
FLOW = Path(".github/workflows/nightly.yml")


def fail(text):
    sys.exit(f"FAILED: {text}")


def check(good, text):
    if not good:
        fail(text)


# --- the split ---------------------------------------------------------------------
def part(number, names):
    run = subprocess.run([sys.executable, PART, str(number)], input="".join(n + "\n" for n in names),
                         capture_output=True, text=True, timeout=30)
    check(run.returncode == 0, f"part {number}: exit {run.returncode}: {run.stderr}")
    return run.stdout.splitlines()


seed = random.SystemRandom().randrange(2**32)
print("seed", seed)
dice = random.Random(seed)
names = [f"crates/{dice.choice('abc')}/src/{dice.randrange(10**9)}.rs" for _ in range(400)]
names += ["crates/a/src/hai từ.rs", "crates/a/src/Kiếm.rs", "crates/a/src/Kie\u0302\u0301m.rs"]
names = list(dict.fromkeys(names))
parts = [part(i, names) for i in range(8)]
for i, got in enumerate(parts):
    want = [n for n in names if int(hashlib.sha256(n.encode()).hexdigest(), 16) % 8 == i]
    check(got == want, f"part {i}: SHA-256 of the name modulo 8, in the given order")
check(sorted(sum(parts, [])) == sorted(names), "every file is in exactly one part")
check(min(map(len, parts)) >= 20, f"even parts: {[len(p) for p in parts]}")
more = names + [f"crates/new/src/{i}.rs" for i in range(50)]
dice.shuffle(more)
for i in range(8):
    check(set(parts[i]) <= set(part(i, more)), f"part {i} changed when files were added")
check(part(0, []) == [], "no files, no output")
for wrong in (["8"], ["-1"], ["x"], [""], [], ["1", "2"]):
    run = subprocess.run([sys.executable, PART, *wrong], input="a\n", capture_output=True, text=True, timeout=30)
    check(run.returncode == 2 and run.stdout == "", f"{wrong}: exit 2 and no file, got {run.returncode}")

# --- one issue -----------------------------------------------------------------------
GH = r'''#!/usr/bin/env python3
import json, os, sys
a = sys.argv[1:]
path = os.environ["FAKE_GH"]
s = json.load(open(path))
s["calls"].append(a)
def opt(name, default=None):
    return a[a.index(name) + 1] if name in a else default
def body():
    f = opt("--body-file")
    return opt("--body") if f is None else sys.stdin.read() if f == "-" else open(f).read()
code = 0
if s.get("down"):
    print("HTTP 503", file=sys.stderr); code = 1
elif a[:2] == ["issue", "list"]:
    state = opt("--state", "open")
    hits = [i for i in s["issues"] if state in ("all", i["state"]) and opt("--label", i["label"]) == i["label"]]
    hits = hits[:int(opt("--limit", "30"))]
    print(json.dumps([{k: i[k] for k in opt("--json").split(",")} for i in hits]))
elif a[:2] == ["issue", "create"]:
    n = 100 + len(s["issues"])
    s["issues"].insert(0, {"number": n, "title": opt("--title"), "body": body(), "label": opt("--label"), "state": "open"})
    print(f"https://github.example/o/r/issues/{n}")
elif a[:2] in (["issue", "edit"], ["issue", "close"]):
    i = next(i for i in s["issues"] if str(i["number"]) == a[2])
    if a[1] == "close":
        i["state"] = "closed"
    else:
        i["body"] = body(); i["title"] = opt("--title", i["title"])
elif a[:2] != ["label", "create"]:
    print("the stand-in does not know:", a, file=sys.stderr); code = 1
json.dump(s, open(path, "w"))
sys.exit(code)
'''
LABEL = "nightly-mutants"
A = "crates/platform/src/db.rs:21:5: replace refusal -> Option<sqlx::Error> with None"
A_MOVED = A.replace(":21:5:", ":87:9:")
B = "crates/server/src/alerts/mod.rs:9:14: replace > with >= in judge"
C = "crates/server/src/http.rs:4:4: replace known_method -> &str with \"xyzzy\""


class Night:
    def __init__(self, root, issues=()):
        self.root, self.state = Path(root), Path(root) / "gh.json"
        (self.root / "bin").mkdir()
        gh = self.root / "bin" / "gh"
        gh.write_text(GH)
        gh.chmod(0o755)
        self.store({"issues": list(issues), "calls": []})
        self.count = 0

    def store(self, value):
        self.state.write_text(json.dumps(value))

    def load(self):
        return json.loads(self.state.read_text())

    def run(self, parts):
        """parts: {number: lines of missed.txt, or None for a part without a result}"""
        self.count += 1
        folder = self.root / f"night{self.count}"
        folder.mkdir()
        for number, missed in parts.items():
            out = folder / f"mutants-{number}" / "mutants.out"
            out.mkdir(parents=True)
            if missed is not None:
                (out / "missed.txt").write_text("".join(m + "\n" for m in missed))
        env = dict(os.environ, PATH=f"{self.root / 'bin'}:{os.environ['PATH']}", FAKE_GH=str(self.state))
        return subprocess.run([sys.executable, ISSUE, str(folder)], env=env, capture_output=True, text=True, timeout=60)

    def open(self):
        return [i for i in self.load()["issues"] if i["state"] == "open" and i["label"] == LABEL]


def home(line):
    """The part that a mutant belongs to: the one of its file."""
    return int(hashlib.sha256(line.split(":")[0].encode()).hexdigest(), 16) % 8


def night(*survivors, missing=()):
    """The result of every part that is not missing, each survivor in the part of its file."""
    return {i: [s for s in survivors if home(s) == i] for i in range(8) if i not in missing}


def ok(run, code=0):
    check(run.returncode == code, f"exit {run.returncode}, expected {code}: {run.stdout}{run.stderr}")


def text(n):
    return n.open()[0]["body"]


def named(n):
    """The survivors that the open issue names."""
    return [w for w, sign in (("A", "replace refusal"), ("B", "in judge"), ("C", "known_method")) if sign in text(n)]


check(len({home(A), home(B), home(C)}) == 3, "this test needs three files of three parts")
with tempfile.TemporaryDirectory() as root:
    n = Night(root, [{"number": 7, "title": "Nightly: surviving mutants", "body": "by hand", "label": "other", "state": "open"}])
    ok(n.run(night()))
    check(len(n.load()["issues"]) == 1, "nothing survived: no issue")
    ok(n.run(night(A)))
    check(len(n.open()) == 1 and named(n) == ["A"], "a survivor opens an issue")
    number = n.open()[0]["number"]

    def same():
        check([i["number"] for i in n.open()] == [number], "the same issue, open, and no second one")

    ok(n.run(night(A_MOVED)))
    same()
    check(text(n).count("replace refusal") == 1 and ":87:" in text(n), "the line of today, once")
    ok(n.run(night(A, B)))
    same()
    check(named(n) == ["A", "B"], f"both are named: {text(n)}")
    check("Missing parts" not in text(n), "no part is missing")

    # A part without a result proves nothing about its own files, and nothing about others.
    ok(n.run(night(C, missing=[home(B)])), 1)
    same()
    check(named(n) == ["B", "C"], f"A is caught, B unknown and kept, C new: {text(n)}")
    check(f"\nMissing parts: {home(B)}\n" in text(n), f"names the missing part: {text(n)}")
    ok(n.run({**night(), home(C): None, home(B): None}), 1)
    same()
    check(named(n) == ["B", "C"], f"a folder without missed.txt is a missing part: {text(n)}")
    both = ", ".join(map(str, sorted([home(B), home(C)])))
    check(f"\nMissing parts: {both}\n" in text(n), f"names both, in order: {text(n)}")
    ok(n.run({}), 1)
    same()
    check(named(n) == ["B", "C"], f"no result at all: everything stays: {text(n)}")
    check("\nMissing parts: 0, 1, 2, 3, 4, 5, 6, 7\n" in text(n), f"names all: {text(n)}")
    ok(n.run(night(B)))
    same()
    check(named(n) == ["B"] and "Missing parts" not in text(n), f"a whole night counts alone: {text(n)}")
    ok(n.run(night()))
    check(n.open() == [], "nothing survives any more: closed")
    check(n.load()["issues"][-1]["state"] == "open", "an issue with another label is not touched")
    ok(n.run(night(missing=[5])), 1)
    check(len(n.open()) == 1 and n.open()[0]["number"] != number, "a missing part opens a new one; the closed one stays closed")
    check(named(n) == [] and "\nMissing parts: 5\n" in text(n), f"it says why: {text(n)}")

    # GitHub accepts 65,536 characters.
    many = [f"crates/a/src/x.rs:{i}:1: replace f{i} -> Result<Vec<String>, anyhow::Error> with Ok(vec![])" for i in range(3000)]
    ok(n.run(night(*many)))
    body = text(n)
    check(len(body) <= 65_536 and "3000" in body and "replace f0 " in body, "cut, with the whole number")
    before = n.load()["issues"]
    n.store({**n.load(), "down": True})
    run = n.run(night(A))
    check(run.returncode not in (0, 2), "GitHub does not answer: the run is red")
    check(n.load()["issues"] == before, "nothing changed")

# --- the workflow ---------------------------------------------------------------------
flow = FLOW.read_text()
code = "\n".join(line.split(" #")[0] for line in flow.splitlines() if not line.lstrip().startswith("#"))
for pattern, why in [
    (r"^on:", "on:"), (r"^\s+schedule:", "a schedule"), (r"cron:\s*[\"']?\d+ \d+ \* \* \*", "every night"),
    (r"workflow_dispatch", "can be started by hand"),
    (r"\[\s*0,\s*1,\s*2,\s*3,\s*4,\s*5,\s*6,\s*7\s*\]", "8 parts"), (r"fail-fast:\s*false", "a red part stops no other"),
    (re.escape(PART), "the split"), (re.escape(ISSUE), "the issue"), (r"cargo mutants\b", "the mutants"),
    (r"if:\s*(\$\{\{\s*)?always\(\)", "the issue is written also when a part fails"),
    (r"cargo[- ]deny\b", "cargo deny"), (r"scripts/tests/test-images\.sh", "the images"),
    (r"issues:\s*write", "may write issues"), (r"contents:\s*read", "reads the code only"),
]:
    check(re.search(pattern, code, re.M), f"{FLOW}: {why}")
for pattern in (r"continue-on-error", r"pull_request", r"--in-diff", r"contents:\s*write", r"write-all", r"\|\|\s*true"):
    check(not re.search(pattern, code), f"{FLOW}: must not hold {pattern}")
uses = re.findall(r"uses:\s*(\S+)", code)
check(uses and all(re.search(r"@[0-9a-f]{40}$", u) for u in uses), "every action is pinned to a commit")
print("nightly.split_and_issue: ok")
PY
