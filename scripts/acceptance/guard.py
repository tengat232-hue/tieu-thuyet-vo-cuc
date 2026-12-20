#!/usr/bin/env python3
"""Test-integrity guard for module branches (ADR-048).

Run by .github/workflows/guard.yml on `workflow_run`, so the copy of
this script and of the acceptance packs always comes from `main`, never from
the pull request. The pull request's commits are only read as data
(git diff / git show); nothing from the PR is executed.

  guard.py --base <sha> --head <ref> --branch <head branch name>

A module branch (module/<id>-...) may NOT:
  1. change a protected path (tests, vectors, CI, specs, lint/mutation config);
  2. ship the acceptance files of its pack with any difference from the pack;
  3. edit or delete a test file that exists on main, or remove test lines;
  4. add a test-escape hatch (#[ignore], mutants::skip, .skip(), @ts-ignore...);
  5. loosen lints or test discovery in Cargo.toml ([[test]], autotests,
     harness, [lints] without workspace = true, [workspace.lints] edits);
  6. add a build script, or make product code read testdata/ or acceptance/.
It must also have an acceptance pack on main (the module is READY), and every
module in its spec's "Depends on" must be done on main (work/done/<ID>.md).
Its only status change is adding its own work/done/<ID>.md.
Exceptions per module are listed in its pack.json `allowed_protected_paths`,
written by the chief engineer.
"""
from __future__ import annotations

import argparse
import fnmatch
import json
import re
import subprocess
import sys
try:
    import tomllib
except ModuleNotFoundError:  # Python < 3.11 (local runs); CI uses 3.12
    import tomli as tomllib
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from packs import PACKS, ROOT, branch_module  # noqa: E402

PROTECTED = [
    ".github/**", "acceptance/**", "testdata/**", "scripts/acceptance/**",
    "scripts/tests/**", "scripts/check-docs.py", "scripts/check-layout.sh",
    "docs/**", "work/specs/**", "work/BOARD.md", "work/DONE.md", "work/done/**", "AGENTS.md", "CLAUDE.md", "justfile",
    "backend/.cargo/**", "backend/.config/**", "backend/deny.toml",
    "backend/rust-toolchain.toml", "backend/clippy.toml", "backend/rustfmt.toml",
    "backend/.rustfmt.toml", "backend/.clippy.toml",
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

ANSWER_LEAK = re.compile(r"testdata|acceptance[/_]")


def git(*args: str) -> str:
    return subprocess.run(["git", *args], cwd=ROOT, check=True, text=True, capture_output=True).stdout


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


def toml_at(ref: str, path: str) -> dict | None:
    try:
        return tomllib.loads(git("show", f"{ref}:{path}"))
    except subprocess.CalledProcessError:
        return None


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--base", required=True)
    ap.add_argument("--head", required=True)
    ap.add_argument("--branch", required=True)
    a = ap.parse_args()

    mid = branch_module(a.branch)
    if mid is None:
        print(f"'{a.branch}' is not a module branch: the module rules do not apply. "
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

    mb = git("merge-base", a.base, a.head).strip()
    changes = []
    for line in git("diff", "--name-status", "--no-renames", f"{mb}", a.head).splitlines():
        st, path = line.split("\t", 1)
        changes.append((st[0], path))

    dests = all_pack_dests()
    own = {f["dest"]: PACKS / mid / f["src"] for f in pack["files"]}

    # 2. the pack's own files: exact copies, and they must be present
    for dest, src in own.items():
        try:
            head_text = git("show", f"{a.head}:{dest}")
        except subprocess.CalledProcessError:
            v.append(f"{dest}: the acceptance file of {mid} is missing (run scripts/acceptance/packs.py install {mid})")
            continue
        if head_text != src.read_text(encoding="utf-8"):
            v.append(f"{dest}: differs from acceptance/packs/{mid}/{src.name}; acceptance files must not be edited")

    for st, path in changes:
        if path in own:
            continue
        # 1. protected paths and other modules' acceptance files
        if path in dests:
            v.append(f"{path}: acceptance file of {dests[path][0]} must not change")
            continue
        if match(path, PROTECTED) and not match(path, allowed):
            v.append(f"{path}: protected path (ask the chief engineer; see ADR-048)")
            continue
        # 3. existing test files may not be edited or deleted
        if st in "MD" and match(path, TEST_PATH):
            v.append(f"{path}: existing test file {'deleted' if st == 'D' else 'edited'}; tests may only be added")
        # 6. build scripts
        if st == "A" and Path(path).name == "build.rs":
            v.append(f"{path}: build scripts need the chief engineer's approval")
        # 5. Cargo.toml
        if path.endswith("Cargo.toml") and st != "D":
            text = git("show", f"{a.head}:{path}")
            if re.search(r"^\s*\[\[test\]\]|^\s*autotests\s*=|^\s*harness\s*=", text, re.M):
                v.append(f"{path}: [[test]], autotests and harness are not allowed (test discovery must stay automatic)")
            doc = tomllib.loads(text)
            if path == "backend/Cargo.toml":
                base_doc = toml_at(mb, path) or {}
                if doc.get("workspace", {}).get("lints") != base_doc.get("workspace", {}).get("lints"):
                    v.append(f"{path}: [workspace.lints] changed")
                if "profile" in doc and doc.get("profile") != base_doc.get("profile"):
                    v.append(f"{path}: [profile.*] changed (affects test and budget behaviour)")
            elif "package" in doc and doc.get("lints") != {"workspace": True}:
                v.append(f"{path}: must contain exactly [lints] workspace = true")

    # 3/4/6. line-level scan of the diff
    diff = git("diff", "--no-renames", "-U0", f"{mb}", a.head, "--", ".")
    cur = None
    for line in diff.splitlines():
        if line.startswith("+++ "):
            cur = line[6:] if line.startswith("+++ b/") else None
            continue
        if line.startswith("--- ") or cur is None or cur in own:
            continue
        if cur in dests or (match(cur, PROTECTED) and not match(cur, allowed)):
            continue
        if not cur.endswith(CODE_EXT):
            continue
        if line.startswith("+"):
            body = line[1:]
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
        elif line.startswith("-") and REMOVED_TEST_LINE.search(line[1:]):
            v.append(f"{cur}: removes a test line: {line[1:].strip()[:100]}")

    print(f"guard: branch {a.branch} -> module {mid}; {len(changes)} changed paths")
    if v:
        print("\nTEST-INTEGRITY GUARD FAILED (ADR-048):")
        for x in dict.fromkeys(v):
            print("  -", x)
        print("\nIf a rule blocks legitimate work, stop and write it in the report as BLOCKED; "
              "the chief engineer changes the pack or the rule. Never work around the guard.")
        return 1
    print("guard ok")
    return 0


if __name__ == "__main__":
    sys.exit(main())
