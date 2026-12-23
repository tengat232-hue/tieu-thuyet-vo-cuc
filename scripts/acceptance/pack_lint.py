#!/usr/bin/env python3
"""Static quality gate for acceptance packs (ADR-048). Runs without building anything.

Packs for modules that are not implemented yet cannot be compiled on main, so
this checks what can be checked without the product code:

  - pack.json is complete and matches its files;
  - every #[test] / #[tokio::test] in a Rust pack is listed in pack.json, and
    every listed Rust test exists (no silent drops, no phantom names);
  - every "Required tests" name in the module's spec is in pack.json (the spec
    name is what coders see; a mismatch is an error in the spec or the pack);
  - the "File scope" of a module that is not done names no path the guard would
    reject (otherwise the coder is told to do what the guard forbids);
  - no test has zero assertions (an empty test always passes);
  - no escape hatch: #[ignore], .skip / .only / .todo, todo!(), unimplemented!(),
    #[should_panic], or a test that returns early;
  - sleeps are warnings: a sleep used to wait for another thread is racy on the
    shared test machine. Justify one with `// pack-lint: allow-sleep <reason>`.

  python3 scripts/acceptance/pack_lint.py            # every pack
  python3 scripts/acceptance/pack_lint.py M0-30      # one pack
Exit code 1 when any error is found.
"""
from __future__ import annotations

import json
import re
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
try:
    from guard import PROTECTED, match  # one list of protected paths, one way to match them
except ModuleNotFoundError:  # guard.py reads TOML: Python < 3.11 needs tomli; CI uses 3.12
    PROTECTED = match = None

ROOT = Path(__file__).resolve().parent.parent.parent
PACKS = ROOT / "acceptance" / "packs"

TEST_ATTR = re.compile(r"^\s*#\[(?:tokio::)?test\b")
FN = re.compile(r"^\s*(?:async\s+)?fn\s+(\w+)\s*\(")
ESCAPE = [
    (re.compile(r"#\[\s*ignore"), "#[ignore]"),
    (re.compile(r"\.(skip|only|todo)\("), ".skip/.only/.todo"),
    (re.compile(r"\btodo!\(|\bunimplemented!\("), "todo!/unimplemented!"),
    (re.compile(r"#\[\s*should_panic"), "#[should_panic] (test must assert, not expect a panic)"),
]
SPEC_REQ = re.compile(r"`([a-z][a-z0-9_]*::[a-z0-9][a-z0-9_]*)`")  # test names only, not Type::ITEM

# "File scope" text that names no path to change. A note is in brackets after a
# space, so the route group in `app/(public)/x` is not one. An exclusion runs
# from "not", "never", "nothing" or "except" to the end of its sentence or line.
SCOPE_NOTE = re.compile(r"\s\((?:[^()]|\([^()]*\))*\)")
SCOPE_EXCLUDED = re.compile(r"(?:^|(?<=\s))(?:not|never|nothing|except)\s.*?(?:\.(?=\s|$)|$)", re.I | re.M)


def scope_paths(spec_text: str) -> list[str]:
    """The paths in backticks in "File scope", with {a, b} lists written out."""
    if "\n## File scope" not in spec_text:
        return []
    section = spec_text.split("\n## File scope", 1)[1].split("\n## ", 1)[0]
    todo = re.findall(r"`([^`\n]+)`", SCOPE_EXCLUDED.sub("", SCOPE_NOTE.sub("", section)))
    out = []
    while todo:
        path = todo.pop(0)
        braces = re.search(r"\{([^{}]*)\}", path)
        if braces:
            todo[:0] = [path[:braces.start()] + part.strip() + path[braces.end():]
                        for part in braces.group(1).split(",")]
        else:
            out.append(path.strip())
    return out


def check_scope(mid: str, pack: dict, spec_text: str) -> list[str]:
    """Paths in the spec's "File scope" that the guard would reject on the module's branch."""
    allowed = [*pack.get("allowed_protected_paths", []), f"work/done/{mid}.md"]
    shipped = {f["dest"] for f in pack.get("files", [])}
    return [
        f"{mid}: work/specs/{mid}.md, File scope names `{path}`, which the guard rejects (protected path). Fix one of: "
        f"ship the file in the pack (pack.json files[].dest), if it is a test or judges the coder's work; "
        f"list the exact path in allowed_protected_paths; or take it out of the File scope"
        for path in dict.fromkeys(scope_paths(spec_text))
        # `docs` without a slash means the directory too
        if (match(path, PROTECTED) or match(path + "/", PROTECTED))
        and path not in shipped and not match(path, allowed)
    ]


def rust_tests(text: str) -> list[tuple[str, int, str]]:
    """(fn name, line, body) for every test function in a Rust file.

    The body runs from the fn line to the next test attribute or to the next
    fn at the same or a lower indent (brace counting breaks on regex strings
    such as "{0,40}", so indentation is used instead).
    """
    lines = text.splitlines()
    out = []
    for i, line in enumerate(lines):
        if not TEST_ATTR.match(line):
            continue
        for j in range(i + 1, min(i + 6, len(lines))):
            m = FN.match(lines[j])
            if not m:
                continue
            indent = len(lines[j]) - len(lines[j].lstrip())
            k = j + 1
            while k < len(lines):
                nxt = lines[k]
                if TEST_ATTR.match(nxt):
                    break
                if FN.match(nxt) and len(nxt) - len(nxt.lstrip()) <= indent:
                    break
                k += 1
            out.append((m.group(1), j + 1, "\n".join(lines[j:k])))
            break
    return out


def check_pack(mid: str) -> tuple[list[str], list[str]]:
    errors: list[str] = []
    warnings: list[str] = []
    pdir = PACKS / mid
    try:
        pack = json.loads((pdir / "pack.json").read_text(encoding="utf-8"))
    except (OSError, ValueError) as exc:
        return [f"{mid}: pack.json unreadable: {exc}"], []

    for key in ("module", "critical", "written_by", "files", "suites", "tests"):
        if key not in pack:
            errors.append(f"{mid}: pack.json has no '{key}'")
    if pack.get("module") != mid:
        errors.append(f"{mid}: pack.json module is {pack.get('module')!r}")
    if not pack.get("tests"):
        errors.append(f"{mid}: pack.json lists no tests")

    needs = {"cargo": ("package", "test_target"), "script": ("script",), "vitest": ("test_files",), "playwright": ("test_files",)}
    for suite in pack.get("suites", []):
        runner = suite.get("runner")
        if runner not in needs:
            errors.append(f"{mid}: unknown runner {runner!r}")
        for key in needs.get(runner, ()):
            if key not in suite:
                errors.append(f"{mid}: {runner} suite has no '{key}'")

    listed = set(pack.get("tests", []))
    rust_fn_names: set[str] = set()
    rust_listed_names: set[str] = set()

    for f in pack.get("files", []):
        src = pdir / f["src"]
        if not src.is_file():
            errors.append(f"{mid}: file {f['src']} listed in pack.json is missing")
            continue
        text = src.read_text(encoding="utf-8")
        if src.suffix == ".rs":
            tests = rust_tests(text)
            for name, line, body in tests:
                rust_fn_names.add(name)
                where = f"{src.name}:{line} {name}"
                if not re.search(r"\bassert(_eq|_ne)?!|\bexpect\(|\bprop_assert", body):
                    errors.append(f"{mid}: {where} has no assertion (it always passes)")
                for pat, label in ESCAPE:
                    if pat.search(body):
                        errors.append(f"{mid}: {where} uses {label}")
                # an early return inside a test is a silent pass unless it is the
                # tail of a spawned helper, so report it for a human to check
                if re.search(r"\breturn;", body):
                    warnings.append(f"{mid}: {where} has an early return: check that no path passes without asserting")
                if re.search(r"\bsleep\(", body) and "pack-lint: allow-sleep" not in body:
                    warnings.append(f"{mid}: {where} sleeps: use a readiness check, or justify with // pack-lint: allow-sleep <reason>")
            for name, _, _ in tests:
                if name not in {t.split("::")[-1] for t in listed}:
                    errors.append(f"{mid}: {src.name} test {name} is not listed in pack.json")
        elif re.search(r"\.(test|spec)\.", src.name) or src.name.endswith("_checks.mjs"):
            if not re.search(r"\bassert\b|\bexpect\(|process\.exit\(1\)|\bfail\(", text):
                errors.append(f"{mid}: {src.name} has no assertions")

    for t in listed:
        if "::" in t and any(f["src"].endswith(".rs") for f in pack.get("files", [])):
            rust_listed_names.add(t.split("::")[-1])
    for name in sorted(rust_listed_names - rust_fn_names):
        errors.append(f"{mid}: pack.json lists {name} but no such test exists in the pack")

    spec = ROOT / "work" / "specs" / f"{mid}.md"
    if spec.is_file():
        text = spec.read_text(encoding="utf-8")
        section = text.split("## Required tests", 1)[1].split("\n## ", 1)[0] if "## Required tests" in text else ""
        for req in sorted(set(SPEC_REQ.findall(section))):
            if req not in listed:
                errors.append(f"{mid}: spec requires {req}, but pack.json does not list it "
                              f"(fix the spec name or the pack; see the spec's naming notes)")
        if match is not None and not (ROOT / "work" / "done" / f"{mid}.md").is_file():
            errors += check_scope(mid, pack, text)
    return errors, warnings


def main() -> int:
    mids = sys.argv[1:] or sorted(p.parent.name for p in PACKS.glob("*/pack.json"))
    total_err = total_warn = 0
    if match is None:
        print("warn   File scopes not checked: guard.py needs Python 3.11 or the tomli package (CI checks them)")
        total_warn += 1
    for mid in mids:
        errors, warnings = check_pack(mid)
        for e in errors:
            print("ERROR  " + e)
        for w in warnings:
            print("warn   " + w)
        total_err += len(errors)
        total_warn += len(warnings)
    print(f"pack lint: {len(mids)} pack(s), {total_err} error(s), {total_warn} warning(s)")
    return 1 if total_err else 0


if __name__ == "__main__":
    sys.exit(main())
