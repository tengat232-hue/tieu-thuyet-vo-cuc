#!/usr/bin/env python3
"""Acceptance packs (ADR-048): install them and run them, strictly.

  packs.py ids [--branch NAME]   print the module IDs whose packs must pass:
                                 every work/done/ module that has a pack, plus the
                                 module of a `module/<id>-...` branch
  packs.py install ID...         copy each pack's files to their destinations
                                 (overwrites whatever is there)
  packs.py run ID...             install, run every suite, and fail unless every
                                 test in pack.json ran and passed (none missing,
                                 none skipped, none ignored, no failures)

Standard library only. Run from the repository root.
"""
from __future__ import annotations

import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
PACKS = ROOT / "acceptance" / "packs"


def branch_module(branch: str) -> str | None:
    """module/m0-28-kernel-text -> M0-28; module/ic-1-x -> IC-1; -v2 suffix ignored."""
    m = re.match(r"^module/([a-z]+[0-9]*)-([0-9]+[a-z]?)-", branch + "-")
    if not m:
        return None
    return f"{m.group(1).upper()}-{m.group(2)}"


def mistyped_module(branch: str) -> bool:
    """module/M0-32-x, module/m032-x, modules/m0-32: meant as a module branch,
    but not recognised as one, so no module rule or pack would apply."""
    return branch.lower().startswith("module") and branch_module(branch) is None


def load(mid: str) -> dict:
    p = PACKS / mid / "pack.json"
    if not p.is_file():
        sys.exit(f"no acceptance pack for {mid} ({p.relative_to(ROOT)}); the module is not READY")
    pack = json.loads(p.read_text(encoding="utf-8"))
    if pack.get("module") != mid:
        sys.exit(f"{p}: module field {pack.get('module')!r} != {mid}")
    return pack


def done_ids() -> list[str]:
    """Modules recorded as done: one file work/done/<ID>.md per module."""
    return sorted(p.stem for p in (ROOT / "work" / "done").glob("*.md")
                  if re.fullmatch(r"[A-Z]+[0-9]*-[0-9]+[a-z]?", p.stem))


def ids(branch: str | None) -> list[str]:
    out = [i for i in done_ids() if (PACKS / i / "pack.json").is_file()]
    if branch:
        if mistyped_module(branch):
            sys.exit(f"{branch!r} is not a valid module branch name: use module/<id>-<name> with the id in lower case")
        # verify/<id>-...: the chief engineer checks a new pack against a
        # candidate implementation before the module becomes READY.
        mid = branch_module(re.sub(r"^verify/", "module/", branch))
        verify_all = branch.startswith("verify/") and not (mid and (PACKS / mid / "pack.json").is_file())
        if mid and mid not in out and not verify_all:
            out.append(mid)
        elif verify_all:
            # verify/<name> without a packed module id: the packs listed in
            # acceptance/verify-ids.txt on that throwaway branch, else every pack.
            listed = ROOT / "acceptance" / "verify-ids.txt"
            want = listed.read_text(encoding="utf-8").split() if listed.is_file() else [
                p.parent.name for p in sorted(PACKS.glob("*/pack.json"))
            ]
            out += [i for i in want if i not in out]
    return out


def install(mid: str) -> dict:
    pack = load(mid)
    for f in pack["files"]:
        src, dest = PACKS / mid / f["src"], ROOT / f["dest"]
        dest.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(src, dest)
        print(f"installed {src.relative_to(ROOT)} -> {f['dest']}")
    return pack


LIBTEST = re.compile(r"^test (\S+) \.\.\. (ok|FAILED|ignored.*)$")


def run_cargo(suite: dict, env: dict) -> dict[str, str]:
    cmd = [
        "cargo", "test", "--manifest-path", str(ROOT / "backend" / "Cargo.toml"),
        "-p", suite["package"], "--test", suite["test_target"],
        "--", "--include-ignored", "--test-threads", "2",
    ]
    print("$", " ".join(cmd), flush=True)
    p = subprocess.run(cmd, env=env, text=True, capture_output=True)
    sys.stdout.write(p.stdout)
    sys.stderr.write(p.stderr)
    results = {}
    for line in p.stdout.splitlines():
        m = LIBTEST.match(line.strip())
        if m:
            results[m.group(1)] = "ok" if m.group(2) == "ok" else m.group(2).split()[0]
    if p.returncode != 0 and not results:
        results["<build>"] = "FAILED"
    return results


def _record(results: dict[str, str], name: str, state: str) -> None:
    if name in results:
        results[name] = "DUPLICATE"
    else:
        results[name] = state


def run_vitest(suite: dict, env: dict) -> dict[str, str]:
    cwd = ROOT / suite.get("cwd", "frontend")
    if not cwd.is_dir():
        print(f"missing directory for vitest suite: {cwd}", flush=True)
        return {"<build>": "FAILED"}
    with tempfile.TemporaryDirectory() as tmp:
        out_file = Path(tmp) / "vitest-results.json"
        cmd = [
            "pnpm", "exec", "vitest", "run",
            # `default` shows what the JSON report leaves out: an error in beforeAll, and console output.
            "--reporter=default", "--reporter=json", f"--outputFile.json={out_file}",
            *suite.get("test_files", []),
        ]
        print(f"$ (cd {suite.get('cwd', 'frontend')} && {' '.join(cmd)})", flush=True)
        try:
            p = subprocess.run(cmd, cwd=str(cwd), env=env, text=True, capture_output=True)
        except OSError as exc:
            print(f"failed to execute vitest: {exc}", flush=True)
            return {"<build>": "FAILED"}
        if p.stdout:
            sys.stdout.write(p.stdout)
        if p.stderr:
            sys.stderr.write(p.stderr)
        results: dict[str, str] = {}
        if not out_file.is_file():
            results["<build>"] = "FAILED"
            return results
        try:
            data = json.loads(out_file.read_text(encoding="utf-8"))
        except json.JSONDecodeError as exc:
            print(f"invalid vitest JSON report: {exc}", flush=True)
            results["<build>"] = "FAILED"
            return results
        for tr in data.get("testResults", []):
            assertions = tr.get("assertionResults", [])
            if tr.get("status") == "failed" and not any(
                a.get("status") == "failed" for a in assertions
            ):
                results["<build>"] = "FAILED"
                if tr.get("message"):
                    print(tr["message"], flush=True)
            for a in assertions:
                ancestors = [t for t in a.get("ancestorTitles", []) if t]
                title = a.get("title", "")
                name = " > ".join([*ancestors, title]) if ancestors else title
                raw = a.get("status", "UNKNOWN")
                if raw == "passed":
                    state = "ok"
                elif raw == "failed":
                    state = "FAILED"
                else:
                    state = raw
                _record(results, name, state)
                print(f"test {name} ... {results[name]}", flush=True)
                if state != "ok":
                    for msg in a.get("failureMessages", []):
                        print(msg, flush=True)
        if p.returncode != 0 and all(v == "ok" for v in results.values()):
            results["<build>"] = "FAILED"
        return results


def _walk_playwright_suites(
    suites: list[dict], ancestors: list[str], results: dict[str, str], depth: int = 0
) -> None:
    for s in suites:
        title = s.get("title", "")
        is_file_suite = depth == 0 and bool(title) and (
            title == s.get("file") or title.endswith((".spec.ts", ".spec.tsx", ".test.ts", ".test.tsx"))
        )
        next_anc = ancestors if (is_file_suite or not title) else [*ancestors, title]
        for spec in s.get("specs", []):
            spec_title = spec.get("title", "")
            base_name = " > ".join([*next_anc, spec_title]) if next_anc else spec_title
            for t in spec.get("tests", []):
                proj = t.get("projectName", "")
                name = f"{base_name} [{proj}]" if proj else base_name
                raw = t.get("status", "UNKNOWN")
                if raw == "expected":
                    state = "ok"
                elif raw == "flaky":
                    state = "FLAKY"
                elif raw == "skipped":
                    state = "skipped"
                else:
                    state = "FAILED"
                _record(results, name, state)
                print(f"test {name} ... {results[name]}", flush=True)
                if state != "ok":
                    for res in t.get("results", []):
                        err = res.get("error", {})
                        if isinstance(err, dict) and err.get("message"):
                            print(err["message"], flush=True)
        _walk_playwright_suites(s.get("suites", []), next_anc, results, depth + 1)


def run_playwright(suite: dict, env: dict) -> dict[str, str]:
    cwd = ROOT / suite.get("cwd", "frontend")
    if not cwd.is_dir():
        print(f"missing directory for playwright suite: {cwd}", flush=True)
        return {"<build>": "FAILED"}
    with tempfile.TemporaryDirectory() as tmp:
        out_file = Path(tmp) / "playwright-results.json"
        pw_env = dict(
            env,
            PLAYWRIGHT_JSON_OUTPUT_NAME=str(out_file),
            PLAYWRIGHT_HTML_OPEN="never",
            NO_COLOR="1",
        )
        cmd = ["pnpm", "exec", "playwright", "test", "--reporter=json"]
        if suite.get("config"):
            cmd += ["--config", suite["config"]]
        cmd += suite.get("test_files", [])
        print(f"$ (cd {suite.get('cwd', 'frontend')} && {' '.join(cmd)})", flush=True)
        try:
            p = subprocess.run(cmd, cwd=str(cwd), env=pw_env, text=True, capture_output=True)
        except OSError as exc:
            print(f"failed to execute playwright: {exc}", flush=True)
            return {"<build>": "FAILED"}
        if p.stdout:
            sys.stdout.write(p.stdout)
        if p.stderr:
            sys.stderr.write(p.stderr)
        results: dict[str, str] = {}
        if not out_file.is_file():
            results["<build>"] = "FAILED"
            return results
        try:
            data = json.loads(out_file.read_text(encoding="utf-8"))
        except json.JSONDecodeError as exc:
            print(f"invalid playwright JSON report: {exc}", flush=True)
            results["<build>"] = "FAILED"
            return results
        _walk_playwright_suites(data.get("suites", []), [], results)
        errors = data.get("errors", [])
        if errors:
            results["<build>"] = "FAILED"
            for err in errors:
                print(err.get("message", str(err)) if isinstance(err, dict) else str(err), flush=True)
        if p.returncode != 0 and all(v == "ok" for v in results.values()):
            results["<build>"] = "FAILED"
        return results


def run_script(suite: dict, env: dict) -> dict[str, str]:
    script = suite["script"]
    print("$ bash", script, flush=True)
    p = subprocess.run(["bash", str(ROOT / script)], env=env)
    return {Path(script).stem: "ok" if p.returncode == 0 else "FAILED"}


RUNNERS = {
    "cargo": run_cargo,
    "script": run_script,
    "vitest": run_vitest,
    "playwright": run_playwright,
}


def run(mids: list[str]) -> int:
    env = dict(os.environ, VOCUC_REPO_ROOT=str(ROOT))
    failures = []
    for mid in mids:
        pack = install(mid)
        got: dict[str, str] = {}
        for suite in pack["suites"]:
            runner = RUNNERS.get(suite["runner"])
            if runner is None:
                sys.exit(f"{mid}: unknown runner {suite['runner']!r}")
            got.update(runner(suite, env))
        for name in pack["tests"]:
            state = got.get(name, "MISSING")
            if state != "ok":
                failures.append(f"{mid} {name}: {state}")
        if "<build>" in got:
            failures.append(f"{mid}: the suite did not build or run")
        print(f"== {mid}: {sum(got.get(n) == 'ok' for n in pack['tests'])}/{len(pack['tests'])} acceptance tests passed", flush=True)
    if failures:
        print("\nACCEPTANCE FAILED (every listed test must run and pass):")
        for f in failures:
            print("  -", f)
        return 1
    print(f"\nacceptance ok: {', '.join(mids) or '(no packs yet)'}")
    return 0


def main(argv: list[str]) -> int:
    if not argv:
        print(__doc__)
        return 2
    cmd, rest = argv[0], argv[1:]
    if cmd == "ids":
        branch = rest[rest.index("--branch") + 1] if "--branch" in rest else None
        print(" ".join(ids(branch)))
        return 0
    if cmd == "install":
        for mid in rest:
            install(mid)
        return 0
    if cmd == "run":
        return run(rest)
    print(__doc__)
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
