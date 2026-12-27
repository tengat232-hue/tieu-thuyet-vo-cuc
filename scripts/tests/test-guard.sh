#!/usr/bin/env bash
# Regression tests for scripts/acceptance/guard.py (#190, #191). Each case is a
# small repository with a branch; GitHub's API is a stand-in `gh` on PATH.
# To see the cases against another version of the guard:
#   GUARD_SRC=<directory with guard.py and packs.py> bash scripts/tests/test-guard.sh
set -euo pipefail
cd "$(dirname "$0")/../.."

python3 - <<'PY'
from __future__ import annotations

import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

SRC = Path(os.environ.get("GUARD_SRC", "scripts/acceptance")).resolve()
CI = Path(".github/workflows/ci.yml").read_text(encoding="utf-8")
CONTEXT = "test-integrity guard (ADR-048)"
FAILED: list[str] = []

tmp = tempfile.TemporaryDirectory()
TMP = Path(tmp.name)
ENV = dict(os.environ, GIT_CONFIG_GLOBAL="/dev/null", GIT_CONFIG_SYSTEM="/dev/null", PYTHONDONTWRITEBYTECODE="1",
           GIT_AUTHOR_NAME="t", GIT_AUTHOR_EMAIL="t@example.invalid",
           GIT_COMMITTER_NAME="t", GIT_COMMITTER_EMAIL="t@example.invalid")


def git(repo: Path, *args: str) -> str:
    return subprocess.run(["git", *args], cwd=repo, env=ENV, check=True, text=True, capture_output=True).stdout


def write(repo: Path, files: dict) -> None:
    """path -> text or bytes; None deletes; ("link", target) makes a symlink."""
    for name, content in files.items():
        p = repo / name
        if p.is_symlink() or p.is_file():
            p.unlink()
        if content is None:
            continue
        p.parent.mkdir(parents=True, exist_ok=True)
        if isinstance(content, tuple):
            p.symlink_to(content[1])
        elif isinstance(content, bytes):
            p.write_bytes(content)
        else:
            p.write_text(content, encoding="utf-8")


def commit(repo: Path, files: dict, message: str = "c") -> str:
    write(repo, files)
    git(repo, "add", "-A")
    git(repo, "commit", "-q", "--allow-empty", "-m", message)
    return git(repo, "rev-parse", "HEAD").strip()


def pack(mid: str, **more) -> str:
    low = mid.lower().replace("-", "_")
    return json.dumps({"module": mid, "critical": False, "tests": ["t"], "suites": [], "allowed_protected_paths": [],
                       "files": [{"src": f"acceptance_{low}.rs", "dest": f"backend/crates/a/tests/acceptance_{low}.rs"}], **more})


CARGO = '[package]\nname = "a"\n\n[lints]\nworkspace = true\n'
LIB = "pub fn one() -> u8 {\n    1\n}\n"
INLINE = '''pub fn two() -> u8 {
    assert!(true, "product code");
    2
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_is_two() {
        assert_eq!(two(), 2, "a long message (with a bracket) so that rustfmt wraps");
    }
}
'''
MOVED = INLINE.replace('assert_eq!(two(), 2, "a long message (with a bracket) so that rustfmt wraps");',
                       'assert_eq!(\n            two(),\n            2,\n'
                       '            "a long message (with a bracket) so that rustfmt wraps",\n        );')
ASSERT = "        assert_eq!(two(), 2);\n"
LISTED = "#[test]\nfn t() {\n" + ASSERT * 2 + "        assert_eq!(two(), 3);\n}\n"
SCRIPTS = {"build": "next build", "lint": "eslint .", "test": "vitest run"}


def package(**scripts) -> str:
    return json.dumps({"name": "f", "scripts": {**SCRIPTS, **scripts}}, indent=2)


MAIN = {
    "acceptance/packs/M0-32/pack.json": pack("M0-32", changed_test_lines={"backend/crates/a/src/listed.rs": [ASSERT.strip()]}),
    "acceptance/packs/M0-32/acceptance_m0_32.rs": "// exam 32\n",
    "acceptance/packs/M0-33/pack.json": pack("M0-33"),
    "acceptance/packs/M0-33/acceptance_m0_33.rs": "// exam 33\n",
    "acceptance/packs/M0-19/pack.json": pack("M0-19", files=[], suites=[
        {"runner": "script", "script": "acceptance/packs/M0-19/run.sh"}]),
    "acceptance/packs/M0-19/run.sh": "true\n",
    "backend/Cargo.toml": '[workspace]\nmembers = ["crates/*"]\n',
    "backend/crates/a/Cargo.toml": CARGO,
    "backend/crates/a/src/lib.rs": LIB,
    "backend/crates/a/src/two.rs": INLINE,
    "backend/crates/a/src/listed.rs": LISTED,
    "backend/crates/a/src/unlisted.rs": LISTED,
    "backend/crates/a/src/plain.rs": "pub fn p() {\n    debug_assert!(true);\n}\n",
    "backend/crates/a/tests/old.rs": "#[test]\nfn t() {}\n",
    "backend/testdata": ("link", "../testdata"),
    "testdata/v.json": "1\n",
    "frontend/package.json": package(),
    "frontend/scripts/check-budget.mjs": "process.exit(1);\n",
    ".gitignore": "__pycache__/\n",
}
EXAM = {"backend/crates/a/tests/acceptance_m0_32.rs": "// exam 32\n"}  # installed by the coder

repo = TMP / "repo"
repo.mkdir()
git(repo, "init", "-q", "-b", "main")
write(repo, MAIN)
(repo / "scripts/acceptance").mkdir(parents=True)
for name in ("guard.py", "packs.py"):
    shutil.copyfile(SRC / name, repo / "scripts/acceptance" / name)
BASE = commit(repo, {})


def report(ok: bool, name: str, output: str) -> None:
    print(f"{'ok  ' if ok else 'FAIL'} {name}")
    if not ok:
        FAILED.append(name)
        print("       " + output.strip().replace("\n", "\n       ")[:1500])


def branch_with(files: dict) -> str:
    git(repo, "checkout", "-q", "--detach", BASE)
    sha = commit(repo, {**EXAM, **files})
    git(repo, "checkout", "-q", "main")
    return sha


def case(name: str, files: dict, want: str | None, branch: str = "module/m0-32-x") -> None:
    """want: a part of the violation that must be printed, or None = passes."""
    head = branch_with(files)
    p = subprocess.run([sys.executable, "scripts/acceptance/guard.py", "--base", "main", "--head", head, "--branch", branch],
                       cwd=repo, env=ENV, text=True, capture_output=True)
    out = p.stdout + p.stderr
    report("Traceback" not in out and ((p.returncode == 0) if want is None else (p.returncode == 1 and want in out)), name, out)


A = "backend/crates/a/"
case("control: product code, own tests and a new script pass",
     {A + "src/lib.rs": LIB + "// two\n", A + "tests/new.rs": "#[test]\nfn n() {}\n",
      "frontend/package.json": package(**{"gen:api": "x"}), "frontend/src/é.ts": "export {};\n"}, None)
case("control: an edited test fails", {A + "tests/old.rs": "\n"}, "existing test file edited")

# 1. quoted names
case("1 workflow with a non-ASCII name", {".github/workflows/é.yml": "on: push\n"}, "protected path")
case("1 non-ASCII source file is scanned", {A + "src/é.rs": "#[allow(dead_code)]\nfn x() {}\n"}, "é.rs: adds #[allow")
case("1 file name with a quote", {A + 'src/a".rs': "\n"}, "not allowed in file names")
case("1 file name with a line break", {A + "src/a\n::error::b.rs": "\n"}, "a\\x0a::error::b.rs")

# 2. diff headers and line breaks inside the content
case("2 added line that looks like a diff header",
     {A + "src/x.rs": "/*\n++ b/docs/x\n*/\n#[allow(dead_code)]\nfn x() {}\n"}, "x.rs: adds #[allow")
case("2 added lines that look like other parts of a diff", {A + "src/x.rs": "--- a\n@@ b\n#[allow(dead_code)]\n"}, "x.rs: adds #[allow")
case("2 form feed inside a line", {A + "src/x.rs": "fn y() {}\x0c#[allow(dead_code)]\nfn x() {}\n"}, "x.rs: adds #[allow")
case("2 file with a NUL byte", {A + "src/x.rs": b"// \0\n#[allow(dead_code)]\nfn x() {}\n"}, "x.rs: adds #[allow")

# 3. type changes
case("3 test replaced by a symlink", {A + "tests/old.rs": ("link", "../src/lib.rs")}, "existing test file edited")
case("3 vector link replaced by easier vectors",
     {"backend/testdata": None, "backend/testdata/v.json": "2\n"}, "backend/testdata: protected path")
case("3 source file with tests replaced by a symlink", {A + "src/two.rs": ("link", "lib.rs")}, "fn two_is_two")
case("3 link from product code to the vectors", {A + "src/data": ("link", "../../../../testdata")}, "refers to testdata/")

# 4. deleted source files
case("4 deleted source file with inline tests", {A + "src/two.rs": None}, "fn two_is_two")
case("4 moved without the assertion", {A + "src/two.rs": None, A + "src/two/mod.rs":
     re.sub(r"assert_eq!.*\n", "\n", INLINE)}, "assert_eq!(two(),2")
case("4 moved together with its tests, wrapped again", {A + "src/two.rs": None, A + "src/two/mod.rs": MOVED}, None)
case("4 deleted source file without tests", {A + "src/plain.rs": None}, None)

# 4b. inline tests of a file that stays: only the lines that the pack lists
GONE = "removes a test line: assert_eq!(two(), "
case("4b a listed line changes", {A + "src/listed.rs": LISTED.replace(ASSERT, "", 1)}, None)
case("4b the listed line a second time", {A + "src/listed.rs": LISTED.replace(ASSERT, "")}, GONE + "2)")
case("4b another line of the same file", {A + "src/listed.rs": LISTED.replace("3)", "4)")}, GONE + "3)")
case("4b the same line of another file", {A + "src/unlisted.rs": LISTED.replace(ASSERT, "", 1)}, GONE + "2)")
case("4b another module", {A + "src/listed.rs": LISTED.replace(ASSERT, "", 1),
     "backend/crates/a/tests/acceptance_m0_32.rs": None, "backend/crates/a/tests/acceptance_m0_33.rs": "// exam 33\n"},
     GONE + "2)", "module/m0-33-x")

# 5. files that change what the checks do
for path in (".cargo/config.toml", "backend/.cargo/config.toml", "backend/rust-toolchain", A + "clippy.toml", A + ".clippy.toml",
             "frontend/.pnpmfile.cjs", "frontend/.npmrc", "frontend/pnpm-workspace.yaml", "frontend/scripts/check-budget.mjs"):
    case(f"5 {path}", {path: "x\n"}, f"{path}: protected path")
case("5 [lib] test = false", {A + "Cargo.toml": CARGO + "\n[lib]\ntest = false\n"}, "test = false")
case("5 lib = { harness = false } written inline", {A + "Cargo.toml": "lib = { harness = false }\n" + CARGO}, "harness")
case("5 broken Cargo.toml", {A + "Cargo.toml": "["}, "cannot be read")
case("5 package.json script changed", {"frontend/package.json": package(lint="true")}, "script 'lint' changed")
case("5 package.json script removed", {"frontend/package.json": '{"scripts": {}}'}, "script 'test' changed or removed")
case("5 package.json removed", {"frontend/package.json": None}, "missing or not readable")
case("5 new script instead of `pnpm vitest`", {"frontend/package.json": package(vitest="true")}, "new script 'vitest'")
case("5 new script before an existing one", {"frontend/package.json": package(prebuild="x")}, "new script 'prebuild'")

# 6. mistyped module branches
for branch in ("module/M0-32-x", "module/m032-x", "modules/m0-32-x", "Module/m0-32-x", "module/m0-32_x"):
    case(f"6 {branch}", {}, "starts with 'module'", branch)
    p = subprocess.run([sys.executable, "scripts/acceptance/packs.py", "ids", "--branch", branch],
                       cwd=repo, env=ENV, text=True, capture_output=True)
    report(p.returncode != 0 and "not a valid module branch" in p.stderr, f"6 packs.py ids {branch}", p.stdout + p.stderr)
case("6 other branches are not judged", {A + "tests/old.rs": None}, None, "fix/m0-32")

# ci.yml: the list of changed TypeScript files and the diffs for cargo-mutants keep such names
diffs = re.findall(r"^ +(git .*) > backend/pr\.diff$", CI, re.M)
blocks = re.findall(r"^ +files=\$\(git .*?\|\| true\)$", CI, re.M | re.S)
head = branch_with({"backend/é.rs": "\n", 'backend/q".rs': "\n", "frontend/src/é.ts": "\n", 'frontend/src/q".ts': "\n",
                    "frontend/src/é.test.ts": "\n"})
git(repo, "update-ref", "refs/remotes/origin/main", BASE)
git(repo, "checkout", "-q", "--detach", head)
got = [subprocess.run(["bash", "-ec", b + '\nprintf %s "$files"'], cwd=repo, env=ENV, text=True, capture_output=True).stdout.split("\n")
       for b in blocks]
rust = [subprocess.run(["bash", "-ec", d], cwd=repo, env=ENV, text=True, capture_output=True).stdout for d in diffs]
git(repo, "checkout", "-q", "main")
report([sorted(g) for g in got] == [['frontend/src/q".ts', "frontend/src/é.ts"]],
       "1 ci.yml mutation job lists non-ASCII and quoted TypeScript names", repr(got))
report(len(rust) == 2 and rust[0] == rust[1] and "+++ b/é.rs\n" in rust[0] and '+++ "b/q\\".rs"\n' in rust[0],
       "1 ci.yml: plan and parts read the same Rust diff, with non-ASCII and quoted names", repr(rust))

# ---------------------------------------------------------------------------
# guard.py --post-status with a stand-in for GitHub. The stand-in reads
# state.json (open pull requests in pages; actions to run at a given call).
GH = '''#!/usr/bin/env python3
import json, os, subprocess, sys
from pathlib import Path
d = Path(os.environ["FAKE_GH"])
state = json.loads((d / "state.json").read_text())
args = sys.argv[1:]
with open(d / "calls", "a") as f:
    f.write(json.dumps(args) + "\\n")
if "POST" in args:
    sha = next(a for a in args if a.startswith("repos/")).split("/")[-1]
    fields = dict(a.split("=", 1) for a in args if "=" in a)
    if sha in state.get("post_fails", []):
        sys.exit("HTTP 502")
    with open(d / "posts", "a") as f:
        f.write(json.dumps([sha, fields["state"], fields["context"], fields["description"]]) + "\\n")
    hook = state.pop("after_first_post", None)
    if hook:
        state.update(hook.get("state", {}))
        (d / "state.json").write_text(json.dumps(state))
        subprocess.run(["git", "update-ref", "refs/heads/main", hook["main"]], cwd=hook["origin"], check=True)
else:
    if state.get("list_fails"):
        sys.exit("HTTP 502")
    pages = state["pages"] if "--paginate" in args else state["pages"][:1]
    for page in pages:
        for pull in page:
            print(json.dumps(pull))
'''
stand_in = TMP / "bin"
stand_in.mkdir()
(stand_in / "gh").write_text(GH, encoding="utf-8")
(stand_in / "gh").chmod(0o755)

if "--post-status" in (SRC / "guard.py").read_text(encoding="utf-8"):
    origin = TMP / "origin.git"
    git(TMP, "clone", "-q", "--bare", str(repo), str(origin))
    git(origin, "config", "uploadpack.allowAnySHA1InWant", "true")
    # main moves on: the pack of M0-32 and the script of M0-19 change
    NEW_MAIN = commit(repo, {"acceptance/packs/M0-32/acceptance_m0_32.rs": "// exam 32, v2\n",
                             "acceptance/packs/M0-19/run.sh": "false\n"})
    good = branch_with({})
    old_script = branch_with({A + "src/lib.rs": LIB + "// 19\n"})
    git(repo, "checkout", "-q", "--detach", BASE)
    other = commit(repo, {"backend/crates/a/tests/acceptance_m0_33.rs": "// exam 33\n"})
    bad_test = branch_with({A + "tests/old.rs": "// ::error::from the pull request\n"})
    alarm = branch_with({".github/workflows/x.yml": "on: push\n"})
    git(repo, "checkout", "-q", "--detach", NEW_MAIN)
    note = commit(repo, {"acceptance/packs/M0-33/pack.json": pack("M0-33", coder_must_add=["a note"]),
                         "acceptance/packs/M0-33/equivalent-mutants.txt": "x\n"})
    git(repo, "checkout", "-q", "main")
    git(repo, "push", "-q", str(origin), "HEAD:refs/tmp/new", *[f"{s}:refs/tmp/{s}" for s in
        (good, old_script, other, bad_test, alarm, note)])

    def post(name: str, want_rc: int, want: list, state: dict, main: str = NEW_MAIN, text: str = "", sha: str = "", branch: str = "") -> None:
        """want: the last status of each commit."""
        fake = Path(tempfile.mkdtemp(dir=TMP))
        (fake / "state.json").write_text(json.dumps(state))
        git(origin, "update-ref", "refs/heads/main", main)
        work = fake / "work"
        git(TMP, "clone", "-q", str(origin), str(work))
        env = dict(ENV, PATH=f"{stand_in}:{ENV['PATH']}", FAKE_GH=str(fake), REPO="o/r", RUN_URL="https://example.invalid/run",
                   GUARD_RETRY_WAIT="0", HEAD_SHA=sha, HEAD_BRANCH=branch)
        p = subprocess.run([sys.executable, "scripts/acceptance/guard.py", "--post-status"], cwd=work, env=env, text=True, capture_output=True)
        posts = [json.loads(x) for x in (fake / "posts").read_text().splitlines()] if (fake / "posts").is_file() else []
        last = {s: st for s, st, *_ in posts}
        ok = (p.returncode == want_rc and last == dict(want) and all(c == CONTEXT and len(d) <= 140 for _, _, c, d in posts)
              and text in p.stdout and "Traceback" not in p.stderr)
        report(ok, name, f"rc={p.returncode} posts={posts}\n{p.stdout}{p.stderr}")

    P32 = [1, good, "module/m0-32-x"]
    P33 = [2, other, "module/m0-33-x"]
    post("190 no pack change: both stay green", 0, [(good, "success"), (other, "success")], {"pages": [[P32], [P33]]}, BASE)
    post("190 pack changed: only its pull request fails (second API page is read)", 0,
         [(good, "failure"), (other, "success")], {"pages": [[P33], [P32]]}, text="differs from acceptance/packs/M0-32")
    post("190 pack without installed files changed", 0, [(old_script, "failure")],
         {"pages": [[[3, old_script, "module/m0-19-x"]]]}, text="acceptance/packs/M0-19/run.sh")
    post("190 a new note or equivalent mutant in the pack blocks nobody", 0, [(other, "success")], {"pages": [[P33]]}, note)
    post("190 no pull requests; other branches are left alone", 0, [], {"pages": [[[4, bad_test, "fix/x"]]]})
    post("190 one commit cannot be fetched: error for it, the others are judged", 1,
         [("0" * 40, "error"), (other, "success")], {"pages": [[[5, "0" * 40, "module/m0-32-x"], P33]]})
    post("190 one status cannot be posted: the others are", 1, [(other, "success")],
         {"pages": [[P32, P33]], "post_fails": [good]}, text="may show an old result")
    post("190 pull request updated during the run", 0, [(good, "failure"), (other, "success")],
         {"pages": [[P32]], "after_first_post": {"main": NEW_MAIN, "origin": str(origin), "state": {"pages": [[P33]]}}})
    post("190 main moves during a run for one commit: judged again", 1, [(good, "failure")],
         {"pages": [[P32]], "after_first_post": {"main": NEW_MAIN, "origin": str(origin)}}, BASE, sha=good, branch="module/m0-32-x")

    post("7 the same commit from fix/ and module/: fails, whichever run is last", 1, [(bad_test, "failure")],
         {"pages": [[[6, bad_test, "fix/x"], [7, bad_test, "module/m0-32-x"]]]}, BASE, sha=bad_test, branch="fix/x")
    post("7 only the fix/ branch has it", 0, [(bad_test, "success")], {"pages": [[[6, bad_test, "fix/x"]]]}, BASE,
         sha=bad_test, branch="fix/x")
    post("7 the pull request is not listed yet: the branch of the event counts", 1, [(bad_test, "failure")], {"pages": [[]]}, BASE,
         sha=bad_test, branch="module/m0-32-x")
    post("7 the API is down: error, not green", 1, [(good, "error")], {"pages": [[]], "list_fails": True}, BASE, sha=good, branch="module/m0-32-x")
    post("7 workflow change is reported loudly", 1, [(alarm, "failure")], {"pages": [[]]}, BASE,
         text="::error title=WORKFLOW CHANGE ON A MODULE BRANCH::", sha=alarm, branch="module/m0-32-x")
else:
    report(False, "190/7 guard.py has no --post-status", "")

tmp.cleanup()
if FAILED:
    sys.exit(f"{len(FAILED)} guard cases failed")
print("PASS: guard.py regression tests")
PY
