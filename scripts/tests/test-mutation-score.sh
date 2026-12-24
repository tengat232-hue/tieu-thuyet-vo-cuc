#!/usr/bin/env bash
# Tests for scripts/acceptance/mutation_score.py, the mutation gate for Rust and TypeScript.
# Every case that makes sense for both languages runs for both.
set -euo pipefail
cd "$(dirname "$0")/../.."

python3 - <<'PY'
from __future__ import annotations

import json
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

tmp = tempfile.TemporaryDirectory()
ROOT = Path(tmp.name)
# A copy, so that the packs below are the only ones the gate sees.
shutil.copytree("scripts/acceptance", ROOT / "scripts/acceptance")
SCRIPT = ROOT / "scripts/acceptance/mutation_score.py"
CRITICAL, NORMAL, UNKNOWN, OTHER = "module/t0-1-x", "module/t0-2-x", "module/t0-9-x", "fix/some-topic"
count = 0


def pack(mid: str, critical: bool) -> Path:
    d = ROOT / "acceptance/packs" / mid
    d.mkdir(parents=True, exist_ok=True)
    (d / "pack.json").write_text(json.dumps({"module": mid, "critical": critical}), encoding="utf-8")
    return d / "equivalent-mutants.txt"


APPROVED = pack("T0-1", True)
pack("T0-2", False)


def gate(*args: object) -> subprocess.CompletedProcess:
    return subprocess.run([sys.executable, str(SCRIPT), *map(str, args)], text=True, capture_output=True)


def expect(r: subprocess.CompletedProcess, code: int, *texts: str) -> None:
    global count
    count += 1
    assert r.returncode == code and "Traceback" not in r.stderr, r
    for text in texts:
        assert text in r.stdout, (text, r)


def fresh() -> Path:
    return Path(tempfile.mkdtemp(dir=ROOT))


# --- Rust: a mutants.out directory as cargo-mutants 27.1.0 writes it ---

RUST_STATUS = {"caught": "CaughtMutant", "missed": "MissedMutant", "timeout": "Timeout", "unviable": "Unviable"}


def rust_line(kind: str, i: int) -> str:
    return f"crates/a/src/lib.rs:{i + 1}:5: replace {kind} -> bool with true"


def rust(caught=0, missed=0, timeout=0, unviable=0, planned=None, code=None, branch=OTHER,
         baseline="Success", phases=(), drop=(), edit=None, raw=None, part=None) -> subprocess.CompletedProcess:
    out = (part or fresh()) / "mutants.out"
    out.mkdir()
    n = {"caught": caught, "missed": missed, "timeout": timeout, "unviable": unviable}
    judged = sum(n.values())
    planned = judged if planned is None else planned
    outcomes = [{"scenario": "Baseline", "summary": baseline, "log_path": "log/baseline.log",
                 "phase_results": list(phases)}] if baseline else []
    for kind, k in n.items():
        (out / f"{kind}.txt").write_text("".join(rust_line(kind, i) + "\n" for i in range(k)), encoding="utf-8")
        outcomes += [{"scenario": {"Mutant": {}}, "summary": RUST_STATUS[kind]}] * k
    (out / "mutants.json").write_text(json.dumps([{}] * planned), encoding="utf-8")
    data = {"outcomes": outcomes, "total_mutants": judged, **n, "success": 0}
    data.update(edit or {})
    (out / "outcomes.json").write_text(json.dumps(data) if raw is None else raw, encoding="utf-8")
    for name in drop:
        (out / name).unlink()
    if code is None:
        code = 3 if timeout else 2 if missed else 0
    if part:
        (part / "exit-code").write_text(f"{code}\n", encoding="utf-8")
    return gate("rust", out, "--exit-code", code, "--branch", branch)


# --- TypeScript: mutation.json and stryker.log as StrykerJS 9.6.1 writes them ---

TS_STATUS = {"caught": "Killed", "missed": "Survived", "timeout": "Timeout", "unviable": "CompileError",
             "uncovered": "NoCoverage", "ignored": "Ignored", "error": "RuntimeError", "pending": "Pending"}


def ts_mutant(status: str, i: int, end: int = 11) -> dict:
    return {"id": str(i), "mutatorName": "ConditionalExpression", "replacement": "true", "status": status,
            "location": {"start": {"line": i + 1, "column": 5}, "end": {"line": i + 1, "column": end}}}


def ts_line(i: int, end: int = 11) -> str:
    return f'src/app/a.ts:{i + 1}:5-{i + 1}:{end}: ConditionalExpression -> "true"'


def typescript(planned=None, code=None, branch=OTHER, files=1, log=None, report=True, raw=None,
               limit=85, mutants=None, **kinds) -> subprocess.CompletedProcess:
    d = fresh()
    if mutants is None:
        mutants = [ts_mutant(TS_STATUS[kind], i) for kind, k in kinds.items() for i in range(k)]
    planned = len(mutants) if planned is None else planned
    if log is None:
        log = f"10:00:00 (1) INFO Instrumenter Instrumented {files} source file(s) with {planned} mutant(s)\n"
    if log is not False:
        (d / "stryker.log").write_text(log, encoding="utf-8")
    if report:
        data = {"files": {"src/app/a.ts": {"mutants": mutants}} if mutants else {},
                "thresholds": {"high": 90, "low": 85, "break": limit}}
        (d / "mutation.json").write_text(json.dumps(data) if raw is None else raw, encoding="utf-8")
    if code is None:
        found = [m["status"] for m in mutants]
        good = found.count("Killed") + found.count("Timeout")
        bad = found.count("Survived") + found.count("NoCoverage")
        code = 1 if limit is not None and good + bad and 100 * good / (good + bad) < limit else 0
    return gate("typescript", d / "mutation.json", "--log", d / "stryker.log", "--exit-code", code,
                "--branch", branch)


# --- the same rules for both languages ---

for run, survivor in ((rust, rust_line("missed", 0)), (typescript, ts_line(0))):
    # a normal pass
    for branch in (CRITICAL, NORMAL, UNKNOWN, OTHER):
        expect(run(caught=3, timeout=1, branch=branch), 0, "score 100.0%")
    expect(run(caught=3, unviable=2), 0, "score 100.0%", "not counted 2")

    # thresholds (ADR-048 item 5): 85% only for a module that is not critical
    expect(run(caught=9, missed=1, branch=NORMAL), 0, "score 90.0% (needs 85%)", survivor)
    expect(run(caught=17, missed=3, branch=NORMAL), 0, "score 85.0% (needs 85%)")
    expect(run(caught=16, missed=3, branch=NORMAL), 1, "score 84.2% (needs 85%)", survivor)
    expect(run(caught=9, missed=1, branch=CRITICAL), 1, "score 90.0% (needs 100%)", survivor)
    # not a module branch, a module without a pack, a verify/ branch: 100%
    for branch in (OTHER, UNKNOWN, "verify/t0-2-x"):
        expect(run(caught=9, missed=1, branch=branch), 1, "score 90.0% (needs 100%)", survivor)

    # nothing to mutate
    expect(run(), 0, "nothing to mutate")
    expect(run(code=4), 1, "did not run to completion")

    # partial results
    expect(run(caught=1, planned=60, branch=NORMAL), 1, "partial result: 1 of 60")
    expect(run(caught=59, planned=60, branch=NORMAL), 1, "partial result: 59 of 60")
    expect(run(caught=2, planned=1), 1, "partial result: 2 of 1")

    # complete results, but not the exit code that belongs to them
    for code in (4, 5, 6, 70, 101, 137, 143):
        expect(run(caught=3, code=code), 1, "did not run to completion")
    expect(run(caught=3, code=1), 1, "did not run to completion")
    expect(run(caught=1, missed=9, code=0, branch=NORMAL), 1, "did not run to completion")

    # an approved equivalent mutant: only its exact line, only in its own module
    APPROVED.write_text(survivor + "\n", encoding="utf-8")
    expect(run(caught=9, missed=1, branch=CRITICAL), 0, "approved equivalent 1", "score 100.0%")
    expect(run(caught=1, missed=1, branch=CRITICAL), 0, "approved equivalent 1", "score 100.0%")
    expect(run(caught=9, missed=2, branch=CRITICAL), 1, "approved equivalent 1", "score 90.0%")
    for branch in (OTHER, UNKNOWN, "module/t0-2-x"):
        expect(run(caught=1, missed=1, branch=branch), 1, "approved equivalent 0")
    APPROVED.write_text(survivor[:-1] + "\n", encoding="utf-8")
    expect(run(caught=9, missed=1, branch=CRITICAL), 1, "approved equivalent 0")
    APPROVED.unlink()

# --- Rust only ---

# "No mutants to filter": exit 0 and no mutants.out at all (CI run 51046858743)
expect(gate("rust", fresh() / "mutants.out", "--exit-code", 0, "--branch", OTHER), 0, "nothing to mutate")
for code in (1, 4, 5, 6, 70, 137):
    expect(gate("rust", fresh() / "mutants.out", "--exit-code", code, "--branch", OTHER), 1, "no mutation results")
# a directory without results
expect(gate("rust", fresh(), "--exit-code", 0, "--branch", OTHER), 1, "no mutation results")
expect(rust(caught=1, drop=["mutants.json"]), 1, "no mutation results")
expect(rust(caught=1, drop=["outcomes.json"]), 1, "no mutation results")
# unreadable results
expect(rust(caught=1, raw="{not json"), 1, "invalid outcomes.json")
expect(rust(caught=1, raw="[]"), 1, "invalid outcomes.json")
expect(rust(caught=1, edit={"outcomes": {}}), 1, "expected 'outcomes' list")
# the baseline failed or did not run: no mutant was tested
for kind, phases in (("Build", [{"phase": "Build", "process_status": {"Failure": 101}}]),
                     ("Test", [{"phase": "Build", "process_status": "Success"},
                               {"phase": "Test", "process_status": {"Failure": 101}}])):
    expect(rust(baseline="Failure", phases=phases, planned=2, code=4), 1, "baseline failed", f"{kind}=")
expect(rust(baseline="Timeout", planned=2, code=4), 1, "summary='Timeout'")
expect(rust(baseline=None, caught=1), 1, "no baseline")
# the lists and outcomes.json do not agree
expect(rust(caught=1, missed=1, drop=["missed.txt"]), 1, "inconsistent mutation results", "missed=1")
expect(rust(caught=1, edit={"caught": 2}), 1, "inconsistent mutation results", "caught=2")

# --- Rust, divided into parts ---


def parts(planned: object, *each: dict, branch=OTHER, remove=()) -> subprocess.CompletedProcess:
    root = fresh()
    for i, kinds in enumerate(each):
        (root / f"mutants-{i}").mkdir()
        rust(part=root / f"mutants-{i}", **kinds)
    for name in remove:
        (root / name).unlink()
    return gate("rust-parts", root, "--planned", planned, "--branch", branch)


expect(parts(5, {"caught": 2}, {"caught": 1, "timeout": 1, "unviable": 1}), 0, "caught 3, timeout 1", "score 100.0%")
expect(parts(2, {"caught": 2}, {}), 0, "score 100.0%")
expect(parts(0), 0, "nothing to mutate")
# the score is that of all parts together, and survivors of every part are shown
expect(parts(20, {"caught": 10}, {"caught": 7, "missed": 3}, branch=NORMAL), 0, "score 85.0%")
expect(parts(20, {"caught": 10}, {"caught": 6, "missed": 4}, branch=NORMAL), 1, "score 80.0%", rust_line("missed", 3))
expect(parts(11, {"caught": 9, "missed": 1}, {"caught": 1}, branch=CRITICAL), 1, "needs 100%", rust_line("missed", 0))
# a part that is missing, was stopped, or is bad fails the gate
expect(parts(4, {"caught": 2}), 1, "partial result: 2 of 4")
expect(parts(4), 1, "partial result: 0 of 4")
expect(parts(4, {"caught": 2}, {"caught": 2}, remove=["mutants-1/exit-code"]), 1, "mutants-1 did not run to completion")
expect(parts(4, {"caught": 2}, {"caught": 1, "planned": 2}), 1, "mutants-1: partial result: 1 of 2")
expect(parts(4, {"caught": 2}, {"baseline": "Failure", "planned": 2, "code": 4}), 1, "mutants-1: baseline failed")
# the plan failed, so the number is unknown
expect(parts(""), 2)
expect(gate("rust-parts", fresh(), "--branch", OTHER), 2)
expect(gate("rust", fresh(), "--branch", OTHER), 2)

# --- TypeScript only ---

# files without mutants that no test loads: Stryker exits 1 and writes no report
NO_TESTS = "INFO Instrumenter Instrumented {} source file(s) with {} mutant(s)\nERROR Stryker No tests were executed.\n"
expect(typescript(report=False, code=1, log=NO_TESTS.format(1, 0)), 0, "nothing to mutate")
# the same with mutants: the change has no tests
expect(typescript(report=False, code=1, log=NO_TESTS.format(1, 5)), 1, "no mutation results", "5 mutants planned")
# any other early stop, and a missing report with exit 0
expect(typescript(report=False, code=1), 1, "no mutation results")
expect(typescript(report=False, code=1, planned=5), 1, "no mutation results")
expect(typescript(report=False, code=0, planned=5), 1, "no mutation results")
expect(typescript(report=False, code=137, log=NO_TESTS.format(1, 0)), 1, "no mutation results")
# the planned number is unknown
expect(typescript(caught=1, log=False), 1, "how many mutants were planned")
expect(typescript(caught=1, log="ERROR Stryker crash\n"), 1, "how many mutants were planned")
# the changed files were not found
expect(typescript(files=0), 1, "none of the changed files")
# unreadable reports
for raw in ("{not json", "[]", "{}", '{"files": {"a": {}}, "thresholds": {}}', '{"files": [], "thresholds": {}}'):
    expect(typescript(raw=raw, planned=1, code=0), 1, "invalid mutation.json")
# uncovered mutants count as survivors, mutants without a verdict as not judged
expect(typescript(caught=9, uncovered=1), 1, "score 90.0% (needs 100%)", ts_line(0))
expect(typescript(caught=3, ignored=1, error=1), 0, "not counted 2")
expect(typescript(caught=9, pending=1, branch=NORMAL), 1, "partial result: 9 of 10")
# no limit in the Stryker configuration: exit 0 with any score
expect(typescript(caught=1, missed=9, limit=None, branch=NORMAL), 1, "score 10.0% (needs 85%)")
# `a && b` and `a` start at the same place: approving one does not approve the other
APPROVED.write_text(ts_line(0, 6) + "\n", encoding="utf-8")
both = [ts_mutant("Survived", 0, 6), ts_mutant("Survived", 0, 11)]
expect(typescript(mutants=both, branch=CRITICAL), 1, "approved equivalent 1", "  - " + ts_line(0, 11))

# without an exit code there is no verdict
r = gate("rust", fresh() / "mutants.out", "--exit-code", "", "--branch", OTHER)
expect(r, 2)

print(f"PASS: mutation_score.py ({count} checks)")
PY
