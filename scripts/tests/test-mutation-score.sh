#!/usr/bin/env bash
# Regression tests for scripts/acceptance/mutation_score.py (exit-code-4 / baseline failures).
set -euo pipefail
cd "$(dirname "$0")/../.."

python3 - <<'PY'
from __future__ import annotations

import json
import subprocess
import sys
import tempfile
from pathlib import Path

SCRIPT = Path("scripts/acceptance/mutation_score.py").resolve()


def run_gate(mutants_dir: Path, branch: str = "verify/test") -> subprocess.CompletedProcess:
    return subprocess.run(
        [sys.executable, str(SCRIPT), str(mutants_dir), "--branch", branch],
        text=True,
        capture_output=True,
    )


def write_dir(base: Path, name: str, outcomes: object = None, files: dict[str, str] | None = None) -> Path:
    d = base / name
    d.mkdir()
    if outcomes is not None:
        if isinstance(outcomes, str):
            (d / "outcomes.json").write_text(outcomes, encoding="utf-8")
        else:
            (d / "outcomes.json").write_text(json.dumps(outcomes), encoding="utf-8")
    for fname, content in (files or {}).items():
        (d / fname).write_text(content, encoding="utf-8")
    return d


with tempfile.TemporaryDirectory() as tmp:
    root = Path(tmp)

    # 1. Missing outcomes.json and empty text files -> fail
    r = run_gate(write_dir(root, "empty"))
    assert r.returncode == 1 and "no mutation results" in r.stdout, r

    # 2. Malformed outcomes.json -> fail
    r = run_gate(write_dir(root, "bad_json", outcomes="{not json"))
    assert r.returncode == 1 and "invalid outcomes.json" in r.stdout, r

    # 3. Non-list outcomes -> fail
    r = run_gate(write_dir(root, "bad_outcomes_type", outcomes={"outcomes": {}}))
    assert r.returncode == 1 and "expected 'outcomes' list" in r.stdout, r

    # 4. Baseline build failure (cargo-mutants exit code 4, 0 mutants) -> fail
    r = run_gate(write_dir(root, "baseline_build_fail", outcomes={
        "outcomes": [{
            "scenario": "Baseline",
            "summary": "Failure",
            "log_path": "log/baseline.log",
            "phase_results": [{"phase": "Build", "process_status": {"Failure": 101}}],
        }],
        "total_mutants": 0, "missed": 0, "caught": 0, "timeout": 0, "unviable": 0,
    }, files={"caught.txt": "", "missed.txt": "", "timeout.txt": ""}))
    assert r.returncode == 1 and "baseline failed" in r.stdout and "Build=" in r.stdout, r
    assert "score 100.0%" not in r.stdout, r

    # 5. Baseline test failure (cargo-mutants exit code 4, 0 mutants) -> fail
    r = run_gate(write_dir(root, "baseline_test_fail", outcomes={
        "outcomes": [{
            "scenario": "Baseline",
            "summary": "Failure",
            "log_path": "log/baseline.log",
            "phase_results": [
                {"phase": "Build", "process_status": "Success"},
                {"phase": "Test", "process_status": {"Failure": 101}},
            ],
        }],
        "total_mutants": 0, "missed": 0, "caught": 0, "timeout": 0, "unviable": 0,
    }))
    assert r.returncode == 1 and "baseline failed" in r.stdout and "Test=" in r.stdout, r
    assert "score 100.0%" not in r.stdout, r

    # 6. Baseline timeout -> fail
    r = run_gate(write_dir(root, "baseline_timeout", outcomes={
        "outcomes": [{"scenario": "Baseline", "summary": "Timeout", "phase_results": []}],
        "total_mutants": 0, "missed": 0, "caught": 0, "timeout": 0, "unviable": 0,
    }))
    assert r.returncode == 1 and "summary='Timeout'" in r.stdout, r

    # 7. outcomes.json reports missed > 0 but missed.txt is missing/empty -> fail
    r = run_gate(write_dir(root, "missing_missed_txt", outcomes={
        "outcomes": [{"scenario": "Baseline", "summary": "Success"}],
        "total_mutants": 1, "missed": 1, "caught": 0, "timeout": 0, "unviable": 0,
    }, files={"missed.txt": ""}))
    assert r.returncode == 1 and "inconsistent mutation results" in r.stdout, r

    # 8. Legitimate 0-mutant diff (no baseline failure) -> pass
    r = run_gate(write_dir(root, "zero_mutants", outcomes={
        "outcomes": [],
        "total_mutants": 0, "missed": 0, "caught": 0, "timeout": 0, "unviable": 0,
    }))
    assert r.returncode == 0 and "score 100.0%" in r.stdout, r

    # 9. Passing baseline + all mutants killed -> pass
    r = run_gate(write_dir(root, "all_killed", outcomes={
        "outcomes": [{"scenario": "Baseline", "summary": "Success"}],
        "total_mutants": 2, "missed": 0, "caught": 1, "timeout": 1, "unviable": 0,
    }, files={"caught.txt": "m1\n", "timeout.txt": "m2\n", "missed.txt": ""}))
    assert r.returncode == 0 and "score 100.0%" in r.stdout, r

    # 10. Passing baseline + 1 missed mutant on critical/non-module branch -> fail
    r = run_gate(write_dir(root, "one_missed", outcomes={
        "outcomes": [{"scenario": "Baseline", "summary": "Success"}],
        "total_mutants": 2, "missed": 1, "caught": 1, "timeout": 0, "unviable": 0,
    }, files={"caught.txt": "m1\n", "missed.txt": "m2\n"}))
    assert r.returncode == 1 and "score 50.0%" in r.stdout and "m2" in r.stdout, r

print("PASS: mutation_score.py regression tests (10/10)")
PY
