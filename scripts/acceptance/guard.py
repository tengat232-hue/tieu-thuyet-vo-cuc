#!/usr/bin/env python3
"""Test-integrity guard for module branches (ADR-048).

Run by .github/workflows/guard.yml on `workflow_run` and on every push to
`main`, so the copy of this script and of the acceptance packs always comes
from `main`, never from the pull request. The pull request's commits are only
read as data (git diff / git cat-file); nothing from the PR is executed.

  guard.py --base <sha> --head <ref> --branch <head branch name>
        judge one branch and print the result
  guard.py --post-status
        judge pull requests and post the commit status (guard.yml only; see
        post_statuses for the environment variables)

A branch that starts with "module" but is not module/<id>-... fails.
A module branch (module/<id>-...) may NOT:
  1. change a protected path (tests, vectors, CI, specs, lint/mutation config),
     change or shadow a script of frontend/package.json that the checks run, or
     use a file name that git has to quote;
  2. ship the acceptance files of its pack with any difference from the pack,
     or hold an old copy of the pack itself;
  3. edit, replace or delete a test file that exists on main, remove test lines,
     or delete a source file whose inline tests do not reappear elsewhere;
  4. add a test-escape hatch (#[ignore], mutants::skip, .skip(), @ts-ignore...);
  5. loosen lints or test discovery in Cargo.toml ([[test]], autotests,
     harness, `test = false`, [lints] without workspace = true, [workspace.lints] edits);
  6. add a build script, or make product code read testdata/ or acceptance/.
It must also have an acceptance pack on main (the module is READY), and every
module in its spec's "Depends on" must be done on main (work/done/<ID>.md).
Its only status change is adding its own work/done/<ID>.md.
Exceptions per module are listed in its pack.json, written by the chief
engineer: `allowed_protected_paths` for rule 1, and for rule 3
`changed_test_lines`: {"<source file>": ["<line>", ...]}. Each entry excuses one
removed line with exactly that text in that file, for inline tests that describe
what this module replaces.
"""
from __future__ import annotations

import argparse
import fnmatch
import json
import os
import re
import secrets
import subprocess
import sys
import time
from collections import Counter
try:
    import tomllib
except ModuleNotFoundError:  # Python < 3.11 (local runs); CI uses 3.12
    import tomli as tomllib
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from packs import PACKS, ROOT, branch_module, mistyped_module  # noqa: E402

PROTECTED = [
    ".github/**", "acceptance/**", "testdata/**", "backend/testdata", "backend/testdata/**", "scripts/acceptance/**",
    "scripts/tests/**", "scripts/check-docs.py", "scripts/check-layout.sh",
    "docs/**", "work/specs/**", "work/BOARD.md", "work/DONE.md", "work/done/**", "AGENTS.md", "CLAUDE.md", "justfile",
    "backend/.config/**", "backend/deny.toml",
    # cargo, rustup, clippy and rustfmt also read these from the root or a crate
    ".cargo/**", "*/.cargo/**", "rust-toolchain", "*/rust-toolchain",
    "rust-toolchain.toml", "*/rust-toolchain.toml", "clippy.toml", "*/clippy.toml",
    ".clippy.toml", "*/.clippy.toml", "rustfmt.toml", "*/rustfmt.toml",
    ".rustfmt.toml", "*/.rustfmt.toml",
    # pnpm runs or obeys these before any check
    ".pnpmfile.*", "*/.pnpmfile.*", ".npmrc", "*/.npmrc",
    "pnpm-workspace.yaml", "*/pnpm-workspace.yaml",
    "frontend/scripts/check-budget.mjs",
    "frontend/vitest.config.*", "frontend/playwright.config.*", "frontend/stryker.conf*",
    "frontend/eslint.config.*", "frontend/.eslintrc*", "frontend/tsconfig*.json",
    "frontend/.prettierrc*", "e2e/playwright.config.*",
]

TEST_PATH = [
    "*/tests/*", "*_test.rs", "*.test.ts", "*.test.tsx", "*.spec.ts", "*.spec.tsx",
    "e2e/*", "scripts/tests/*",
]

CODE_EXT = (".rs", ".ts", ".tsx", ".js", ".jsx", ".mjs", ".cjs", ".sh", ".py")

ESCAPES = [
    (r"#\s*\[\s*ignore", "#[ignore]"),
    (r"mutants\s*::\s*skip", "mutants::skip"),
    (r"cfg!\s*\(\s*test\s*\)", "cfg!(test): behaviour that depends on being tested"),
    (r"cfg\s*\(\s*not\s*\(\s*test", "cfg(not(test))"),
    (r"#!?\s*\[\s*allow\s*\(", "#[allow(...)] lint suppression"),
    (r"#!?\s*\[\s*expect\s*\(", "#[expect(...)] lint suppression"),
    (r"\b(it|test|describe|suite|bench)\s*\.\s*(skip|only|todo|fixme|skipIf|runIf)\b", ".skip/.only/.todo"),
    (r"\b(xit|xdescribe|xtest|fit|fdescribe)\s*\(", "x/f-prefixed test"),
    (r"@ts-(ignore|nocheck|expect-error)", "@ts-ignore/@ts-nocheck/@ts-expect-error"),
    (r"eslint-disable", "eslint-disable"),
    (r"(istanbul|c8|v8)\s+ignore", "coverage ignore"),
    (r"Stryker\s+disable", "Stryker disable"),
    (r"\bset\s+\+e\b|\|\|\s*true\b|\|\|\s*:\s*$", "error suppression in a script"),
]
SHELL_ONLY = {"error suppression in a script"}

REMOVED_TEST_LINE = re.compile(r"#\s*\[\s*(tokio::)?test\b|\bproptest!|\b(prop_|debug_)?assert(_eq|_ne)?!")

# inline tests of a deleted source file (see lost_tests)
TEST_REGION = re.compile(r"#\s*\[\s*(cfg\s*\(\s*test\b|(\w+::)*test\b)|\bproptest!")
TEST_FN = re.compile(r"#\s*\[\s*(?:\w+::)*test\b[^\]]*\]\s*(?:#\s*\[[^\]]*\]\s*)*(?:async\s+)?fn\s+(\w+)")
ASSERTION = re.compile(r"\b(?:prop_|debug_)?assert(?:_eq|_ne)?!\s*[(\[{]")
STRING_OR_BRACKET = re.compile(r'"(?:\\.|[^"\\])*"|\'(?:\\.|[^\\\'])\'|[()\[\]{}]', re.S)

ANSWER_LEAK = re.compile(r"testdata|acceptance[/_]")

# git quotes these in its output even with core.quotePath=false, and the
# mutation jobs of ci.yml read file names from that output.
ODD_NAME = re.compile("[\x00-\x1f\x7f-\x9f\"\\\\\u2028\u2029\udc80-\udcff]")

FE_PACKAGE = "frontend/package.json"
# `pnpm <name>` in the justfile runs a package.json script of that name before
# the installed tool, so such a script would replace the tool.
CHECK_TOOLS = {"vitest", "playwright", "stryker", "eslint", "tsc", "next"}
INSTALL_HOOKS = {"preinstall", "install", "postinstall", "preprepare", "prepare", "postprepare",
                 "prepublish", "dependencies", "pnpm:devPreinstall"}

WORKFLOW_ALARM = "WORKFLOW CHANGE ON A MODULE BRANCH"


def git_bytes(*args: str) -> bytes:
    return subprocess.run(["git", "--literal-pathspecs", "-c", "core.quotePath=false", *args],
                          cwd=ROOT, check=True, capture_output=True).stdout


def git(*args: str) -> str:
    """Output as text, without newline translation: a lone CR or a form feed in
    a file must not look like the start of a new line."""
    return git_bytes(*args).decode("utf-8", "surrogateescape")


def blob(ref: str, path: str) -> bytes | None:
    try:
        return git_bytes("cat-file", "blob", f"{ref}:{path}")
    except subprocess.CalledProcessError:
        return None


def printable(text: str) -> str:
    """No line breaks or control characters from a pull request in the log."""
    return re.sub("[\x00-\x08\x0a-\x1f\x7f-\x9f\u2028\u2029\udc80-\udcff]",
                  lambda m: f"\\x{ord(m.group()) & 0xffff:02x}", text)


def match(path: str, globs: list[str]) -> bool:
    return any(fnmatch.fnmatch(path, g) for g in globs)


def pack_of(mid: str) -> dict | None:
    p = PACKS / mid / "pack.json"
    return json.loads(p.read_text(encoding="utf-8")) if p.is_file() else None


def all_pack_dests() -> dict[str, tuple[str, Path]]:
    out = {}
    for pj in PACKS.glob("*/pack.json"):
        pack = json.loads(pj.read_text(encoding="utf-8"))
        for f in pack["files"]:
            out[f["dest"]] = (pack["module"], pj.parent / f["src"])
    return out


def changed_paths(base: str, head: str) -> list[tuple[str, str, bool]]:
    """(status, path, is a symlink at head) for every changed path."""
    fields = git("diff", "--raw", "-z", "--no-renames", base, head).split("\0")
    return [(meta.split()[4][0], path, meta.split()[1] == "120000")
            for meta, path in zip(fields[0::2], fields[1::2])]


def changed_lines(base: str, head: str, path: str) -> list[str]:
    """The added (+) and removed (-) lines of one file, never a diff header."""
    out, in_hunk = [], False
    for line in git("diff", "--no-renames", "--no-ext-diff", "--no-textconv", "--no-color",
                    "--text", "-U0", base, head, "--", path).split("\n"):
        if line.startswith("diff "):  # a type change gives two diffs for one path
            in_hunk = False
        elif line.startswith("@@"):
            in_hunk = True
        elif in_hunk and line[:1] in ("+", "-"):
            out.append(line)
    return out


def assertions(text: str) -> list[str]:
    """Every whole assert statement without white space, so that rustfmt may
    wrap a moved line in another way."""
    out = []
    for m in ASSERTION.finditer(text):
        depth, end = 1, m.end()
        for t in STRING_OR_BRACKET.finditer(text, m.end()):
            depth += (t.group() in "([{") - (t.group() in ")]}")
            end = t.end()
            if depth == 0:
                break
        out.append(re.sub(r",([)\]}])", r"\1", re.sub(r"\s+", "", text[m.start():end])))
    return out


def lost_tests(removed: str, added: str) -> list[str]:
    """Inline tests of a deleted source file that the branch adds nowhere else.
    Moving code together with its tests is normal work and is allowed."""
    region = TEST_REGION.search(removed)
    if region is None:
        return []
    removed = removed[region.start():]
    fns = Counter(TEST_FN.findall(removed)) - Counter(TEST_FN.findall(added))
    asserts = Counter(assertions(removed)) - Counter(assertions(added))
    return [f"fn {n}" for n in fns] + list(asserts)


def cargo_problems(path: str, text: str, mb: str) -> list[str]:
    try:
        doc = tomllib.loads(text)
        out = []
        targets = [t for kind in ("bin", "bench", "example", "test") for t in doc.get(kind, [])]
        targets.append(doc.get("lib", {}))
        if "test" in doc or "autotests" in doc.get("package", {}) or any("harness" in t for t in targets):
            out.append(f"{path}: [[test]], autotests and harness are not allowed (test discovery must stay automatic)")
        if any(t.get("test") is False for t in targets):
            out.append(f"{path}: test = false is not allowed (it switches off the unit tests of that target)")
        if path == "backend/Cargo.toml":
            base_doc = tomllib.loads((blob(mb, path) or b"").decode("utf-8"))
            if doc.get("workspace", {}).get("lints") != base_doc.get("workspace", {}).get("lints"):
                out.append(f"{path}: [workspace.lints] changed")
            if "profile" in doc and doc.get("profile") != base_doc.get("profile"):
                out.append(f"{path}: [profile.*] changed (affects test and budget behaviour)")
        elif "package" in doc and doc.get("lints") != {"workspace": True}:
            out.append(f"{path}: must contain exactly [lints] workspace = true")
        return out
    except (ValueError, AttributeError, TypeError) as exc:
        return [f"{path}: cannot be read as a Cargo manifest ({exc})"]


def script_problems(mb: str, head: str) -> list[str]:
    """package.json scripts are what `just check-fe`, `test-fe` and `e2e` run."""
    base_text = blob(mb, FE_PACKAGE)
    if base_text is None:
        return []
    base = json.loads(base_text).get("scripts", {})
    try:
        new = dict(json.loads(blob(head, FE_PACKAGE) or b"").get("scripts", {}))
    except (ValueError, AttributeError, TypeError):
        return [f"{FE_PACKAGE}: missing or not readable"]
    out = [f"{FE_PACKAGE}: script {n!r} changed or removed" for n in base if new.get(n) != base[n]]
    reserved = INSTALL_HOOKS | CHECK_TOOLS | {h + n for h in ("pre", "post") for n in {*base, *CHECK_TOOLS}}
    out += [f"{FE_PACKAGE}: new script {n!r} would run inside, or instead of, an existing check"
            for n in new if n not in base and n in reserved]
    return out


def stale_pack_files(mid: str, pack: dict, head: str, changed: set[str]) -> list[str]:
    """Files of the module's own pack that changed on main after the branch
    last merged main: its acceptance result then belongs to an old exam. Only
    what decides the exam counts, so a new note in pack.json blocks nobody."""
    def exam(raw: bytes) -> dict | None:
        try:
            doc = json.loads(raw)
            return {k: doc.get(k) for k in ("files", "suites", "tests", "critical")}
        except (ValueError, AttributeError):
            return None

    paths = {p.relative_to(ROOT).as_posix() for p in (PACKS / mid).rglob("*") if p.is_file()}
    paths |= {s["script"] for s in pack.get("suites", []) if "script" in s}
    paths -= {f["dest"] for f in pack["files"]} | {f"acceptance/packs/{mid}/equivalent-mutants.txt"}
    out = []
    for path in sorted(paths - changed):  # a path the branch changed itself is reported by rule 1
        if not (ROOT / path).is_file():
            continue
        want, got = (ROOT / path).read_bytes(), blob(head, path)
        if path.endswith("/pack.json") and got is not None:
            want, got = exam(want), exam(got)
        if want != got:
            out.append(path)
    return out


def judge(base: str, head: str, branch: str) -> int:
    mid = branch_module(branch)
    if mistyped_module(branch):
        print(f"TEST-INTEGRITY GUARD FAILED (ADR-048):\n  - '{printable(branch)}' starts with 'module' but is not "
              "module/<id>-<name> with the id in lower case, such as module/m0-32-api-client: "
              "push the work to a branch with the right name")
        return 1
    if mid is None:
        print(f"'{printable(branch)}' is not a module branch: the module rules do not apply. "
              "Only the owner and the chief engineer push other branches; the owner checks the author.")
        return 0

    v: list[str] = []
    pack = pack_of(mid)
    if pack is None:
        v.append(f"{mid} has no acceptance pack on main (acceptance/packs/{mid}/): the module is not READY yet")
        pack = {"files": [], "allowed_protected_paths": []}
    allowed = [*pack.get("allowed_protected_paths", []), f"work/done/{mid}.md"]

    # dependencies must already be merged: building on an unmerged branch is
    # what makes pull requests carry each other's files and conflict.
    spec = ROOT / "work" / "specs" / f"{mid}.md"
    dep_line = re.search(r"^- Depends on: (.*)$", spec.read_text(encoding="utf-8"), re.M) if spec.is_file() else None
    for dep in [d.strip() for d in dep_line.group(1).split(",")] if dep_line else []:
        if re.fullmatch(r"[A-Z]+[0-9]*-[0-9]+[a-z]?", dep) and not (ROOT / "work" / "done" / f"{dep}.md").is_file():
            v.append(f"dependency {dep} is not done on main yet (work/done/{dep}.md is missing): "
                     f"wait until its PR is merged, then merge origin/main into this branch")

    mb = git("merge-base", base, head).strip()
    changes = changed_paths(mb, head)

    dests = all_pack_dests()
    own = {f["dest"]: PACKS / mid / f["src"] for f in pack["files"]}

    # 2. the pack's own files: exact copies, and they must be present
    for dest, src in own.items():
        head_file = blob(head, dest)
        if head_file is None:
            v.append(f"{dest}: the acceptance file of {mid} is missing (run scripts/acceptance/packs.py install {mid})")
        elif head_file != src.read_bytes():
            v.append(f"{dest}: differs from acceptance/packs/{mid}/{src.name}; acceptance files must not be edited")
    stale = stale_pack_files(mid, pack, head, {path for _, path, _ in changes})
    if stale:
        v.append(f"the acceptance pack of {mid} changed on main ({', '.join(stale)}): run git merge origin/main, "
                 f"then scripts/acceptance/packs.py install {mid}, commit and push")

    for st, path, _ in changes:
        if path in own:
            continue
        if ODD_NAME.search(path):
            v.append(f"{path}: control characters, quotes, backslashes and invalid UTF-8 are not allowed in file names")
        # 1. protected paths and other modules' acceptance files
        if path in dests:
            v.append(f"{path}: acceptance file of {dests[path][0]} must not change")
            continue
        if match(path, PROTECTED) and not match(path, allowed):
            v.append(f"{path}: protected path (ask the chief engineer; see ADR-048)")
            continue
        # 3. existing test files may not be edited, replaced (status T) or deleted
        if st != "A" and match(path, TEST_PATH):
            v.append(f"{path}: existing test file {'deleted' if st == 'D' else 'edited'}; tests may only be added")
        # 6. build scripts
        if st == "A" and Path(path).name == "build.rs":
            v.append(f"{path}: build scripts need the chief engineer's approval")
        # 5. Cargo.toml and package.json
        if path.endswith("Cargo.toml") and st != "D":
            v += cargo_problems(path, git("show", f"{head}:{path}"), mb)
        if path == FE_PACKAGE:
            v += script_problems(mb, head)

    # 3/4/6. line-level scan, one file at a time
    gone: list[tuple[str, str]] = []
    added_rust: list[str] = []
    for st, cur, is_link in changes:
        if cur in own or cur in dests or (match(cur, PROTECTED) and not match(cur, allowed)):
            continue
        if not (is_link or cur.endswith(CODE_EXT)):
            continue
        lines = changed_lines(mb, head, cur)
        added = [line[1:] for line in lines if line[0] == "+"]
        removed = [line[1:] for line in lines if line[0] == "-"]
        if cur.endswith(".rs"):
            added_rust += added
        for body in added:
            for pat, label in ESCAPES:
                if label in SHELL_ONLY and not cur.endswith(".sh"):
                    continue
                if re.search(pat, body):
                    v.append(f"{cur}: adds {label}: {body.strip()[:100]}")
            is_test = match(cur, TEST_PATH)
            is_comment = re.match(r"\s*(//|/\*|\*|#(?!\[))", body) is not None
            if (not is_test and not is_comment and ANSWER_LEAK.search(body)
                    and ("/src/" in cur or cur.startswith("frontend/src/"))):
                v.append(f"{cur}: product code refers to testdata/ or acceptance/: {body.strip()[:100]}")
        if st in "DT":
            # a deleted or replaced test file is already reported above
            if cur.endswith(".rs") and not match(cur, TEST_PATH):
                gone.append((cur, "\n".join(removed)))
        else:
            excused = Counter(pack.get("changed_test_lines", {}).get(cur, []))
            for line in (body.strip() for body in removed if REMOVED_TEST_LINE.search(body)):
                if excused[line] > 0:
                    excused[line] -= 1
                    print(f"guard: {printable(cur)}: removes a test line that the pack lists: {printable(line)[:100]}")
                else:
                    v.append(f"{cur}: removes a test line: {line[:100]}")
    for cur, text in gone:
        lost = lost_tests(text, "\n".join(added_rust))
        if lost:
            v.append(f"{cur}: deleted, and {len(lost)} of its inline test parts are in no other file of this branch "
                     f"(move them unchanged): {'; '.join(x[:80] for x in lost[:5])}")

    print(f"guard: branch {branch} -> module {mid}; {len(changes)} changed paths")
    if any(path.startswith(".github/") for _, path, _ in changes):
        print(f"{WORKFLOW_ALARM}: a workflow in a branch of this repository can post the guard's status itself. "
              "Do not merge on a green status; read the workflow change first.")
    if v:
        print("\nTEST-INTEGRITY GUARD FAILED (ADR-048):")
        for x in dict.fromkeys(v):
            print("  -", printable(x))
        print("\nIf a rule blocks legitimate work, stop and write it in the report as BLOCKED; "
              "the chief engineer changes the pack or the rule. Never work around the guard.")
        return 1
    print("guard ok")
    return 0


# --- posting the commit status (guard.yml) ---------------------------------

CONTEXT = "test-integrity guard (ADR-048)"  # branch protection matches this name


def attempt(cmd: list[str]) -> str:
    """Run a command that needs the network: three tries, then raise."""
    for left in (2, 1, 0):
        p = subprocess.run(cmd, cwd=ROOT, capture_output=True, text=True, encoding="utf-8", errors="replace")
        if p.returncode == 0:
            return p.stdout
        if left:
            time.sleep(float(os.environ.get("GUARD_RETRY_WAIT", "5")))
    raise RuntimeError(f"{' '.join(cmd[:3])} failed: {printable(p.stderr.strip())[:300]}")


def sync_main() -> str:
    """Bring the working tree (rules and packs) to the newest main."""
    attempt(["git", "fetch", "-q", "--no-tags", "origin", "+refs/heads/main:refs/remotes/origin/main"])
    tip = git("rev-parse", "refs/remotes/origin/main").strip()
    if tip != git("rev-parse", "HEAD").strip():
        git("checkout", "-q", "--detach", tip)
    return tip


def open_pulls(repo: str) -> list[tuple[int, str, str]]:
    out = attempt(["gh", "api", "--paginate",
                   f"repos/{repo}/pulls?state=open&sort=created&direction=asc&per_page=100",
                   "--jq", ".[] | [.number, .head.sha, .head.ref] | @json"])
    return [tuple(json.loads(line)) for line in out.splitlines() if line.strip()]


def judge_commit(tip: str, sha: str, branches: list[str]) -> tuple[bool, bool]:
    """(every branch passes, one of them changes a workflow). Each branch is
    judged in its own process: a crash is a failure of that branch only, and
    the script of the main being judged against is the one that runs."""
    attempt(["git", "fetch", "-q", "--no-tags", "--no-recurse-submodules", "origin", sha])
    passed, alarm = True, False
    for branch in branches:
        p = subprocess.run([sys.executable, str(Path(__file__).resolve()), "--base", tip, "--head", sha,
                            f"--branch={branch}"], cwd=ROOT, capture_output=True, text=True,
                           encoding="utf-8", errors="replace")
        # file names and code from the pull request must not become runner commands
        token = secrets.token_hex(16)
        print(f"::stop-commands::{token}\n{p.stdout}{p.stderr}\n::{token}::", flush=True)
        passed = passed and p.returncode == 0
        alarm = alarm or WORKFLOW_ALARM in p.stdout
    return passed, alarm


def post_statuses() -> int:
    """Judge commits against the newest main and post the result on them.

    REPO, RUN_URL, GH_TOKEN; and for one commit HEAD_SHA and HEAD_BRANCH (a CI
    run was requested for it). Without HEAD_SHA (a push to main): the head
    commits of all open pull requests from module branches.

    A status belongs to a commit, not to a pull request, so a commit passes
    only if every open pull request with that head commit passes.

    Two runs for the same commit can overlap when main moves. So after posting,
    each run looks at main and at the pull requests again and repeats what
    changed: the last run to post has always judged against the newest main.
    """
    repo, run_url = os.environ["REPO"], os.environ["RUN_URL"]
    only, only_branch = os.environ.get("HEAD_SHA", ""), os.environ.get("HEAD_BRANCH", "")

    def post(sha: str, state: str, description: str) -> None:
        attempt(["gh", "api", "-X", "POST", f"repos/{repo}/statuses/{sha}", "-f", f"state={state}",
                 "-f", f"context={CONTEXT}", "-f", f"description={description}", "-f", f"target_url={run_url}"])

    judged: dict[str, tuple[str, frozenset]] = {}
    states: dict[str, str] = {}
    trouble = False
    for _ in range(10):
        try:
            tip = sync_main()
            groups: dict[str, dict[str, str]] = {}
            for number, sha, branch in open_pulls(repo):
                groups.setdefault(sha, {})[branch] = f"#{number}"
        except (RuntimeError, subprocess.CalledProcessError, ValueError) as exc:
            print(f"cannot read main or the pull requests: {exc}")
            if only:
                post(only, "error", "the guard could not run: re-run it from Details")
            return 1
        if only:
            groups = {only: {only_branch: "this run", **groups.get(only, {})}}
        else:
            groups = {s: b for s, b in groups.items() if any(n.lower().startswith("module") for n in b)}
        todo = {s: b for s, b in groups.items() if judged.get(s) != (tip, frozenset(b))}
        if not todo:
            bad = sorted(s[:12] for s, state in states.items() if state != "success")
            print(f"done: {len(states)} commits judged, not passing: {', '.join(bad) or 'none'}")
            # A push to main is not at fault for a pull request that fails.
            return 1 if trouble or (only and bad) else 0
        for sha, branches in todo.items():
            judged[sha] = (tip, frozenset(branches))
            print(f"== {sha} against main {tip[:12]}: "
                  + ", ".join(f"{n} {printable(b)}" for b, n in branches.items()), flush=True)
            try:
                passed, alarm = judge_commit(tip, sha, sorted(branches))
                state = "success" if passed else "failure"
                text = "guard ok" if passed else "test-integrity violations: open Details"
                if alarm:
                    text = "this branch changes a workflow: open Details"
                    print(f"::error title={WORKFLOW_ALARM}::commit {sha}: read the workflow change before merging")
            except (RuntimeError, OSError) as exc:
                print(exc)
                state, text, trouble = "error", "the guard could not run: re-run it from Details", True
            states[sha] = state
            try:
                post(sha, state, f"{text} (main {tip[:12]})")
            except (RuntimeError, OSError) as exc:  # the other commits still need their result
                print(f"::error title=guard status not posted::commit {sha} may show an old result")
                print(exc)
                trouble = True
    print("main or the pull requests kept changing: giving up")
    return 1


def main() -> int:
    sys.stdout.reconfigure(errors="backslashreplace")
    ap = argparse.ArgumentParser()
    ap.add_argument("--base")
    ap.add_argument("--head")
    ap.add_argument("--branch")
    ap.add_argument("--post-status", action="store_true")
    a = ap.parse_args()
    if a.post_status:
        return post_statuses()
    if not (a.base and a.head and a.branch):
        ap.error("--base, --head and --branch are required")
    return judge(a.base, a.head, a.branch)


if __name__ == "__main__":
    sys.exit(main())
