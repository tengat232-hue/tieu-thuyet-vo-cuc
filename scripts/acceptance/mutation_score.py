#!/usr/bin/env python3
"""Mutation score gate (ADR-047, enforced by ADR-048).

  mutation_score.py <mutants.out dir> --branch <head branch name>

Score = (caught + timeout) / (caught + timeout + missed - approved equivalents).
Critical modules (pack.json "critical": true) and any branch that is not a
module branch need 100%; other modules need 85%. Approved equivalent mutants
are listed, one exact line from missed.txt each, in
acceptance/packs/<ID>/equivalent-mutants.txt; only the chief engineer adds
lines there, after reading the coder's argument in the report.
"""
from __future__ import annotations

import json
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from packs import PACKS, branch_module  # noqa: E402


def lines(p: Path) -> list[str]:
    return [x.strip() for x in p.read_text(encoding="utf-8").splitlines() if x.strip()] if p.is_file() else []


def validate_outcomes(out: Path, caught: list[str], timeout: list[str], missed: list[str]) -> str | None:
    outcomes_path = out / "outcomes.json"
    if not outcomes_path.is_file():
        if not (caught or missed or timeout):
            return f"no mutation results in {out}: cargo-mutants did not run to completion"
        return None
    try:
        data = json.loads(outcomes_path.read_text(encoding="utf-8"))
    except (OSError, ValueError) as exc:
        return f"invalid outcomes.json in {out}: {exc}"
    if not isinstance(data, dict):
        return f"invalid outcomes.json in {out}: expected JSON object"
    outcomes = data.get("outcomes", [])
    if not isinstance(outcomes, list):
        return f"invalid outcomes.json in {out}: expected 'outcomes' list"
    for entry in outcomes:
        if isinstance(entry, dict) and entry.get("scenario") == "Baseline":
            summary = entry.get("summary")
            if summary != "Success":
                phases = [
                    f"{p.get('phase')}={p.get('process_status')}"
                    for p in entry.get("phase_results", [])
                    if isinstance(p, dict) and p.get("process_status") != "Success"
                ]
                detail = f" ({', '.join(phases)})" if phases else ""
                log_path = entry.get("log_path")
                log_note = f"; see {out / log_path}" if isinstance(log_path, str) else ""
                return (f"baseline failed in {outcomes_path}: summary={summary!r}{detail}"
                        f": cargo-mutants did not run to completion{log_note}")
    for key, items in (("caught", caught), ("timeout", timeout), ("missed", missed)):
        count = data.get(key, 0)
        if isinstance(count, int) and not isinstance(count, bool) and count > 0 and not items:
            return f"inconsistent mutation results in {out}: outcomes.json reports {key}={count} but {key}.txt is empty or missing"
    return None


def main(argv: list[str]) -> int:
    out = Path(argv[0])
    branch = argv[argv.index("--branch") + 1] if "--branch" in argv else ""
    mid = branch_module(branch)
    critical, equivalents = True, set()
    if mid:
        pj = PACKS / mid / "pack.json"
        if pj.is_file():
            critical = bool(json.loads(pj.read_text(encoding="utf-8")).get("critical", False))
        equivalents = set(lines(PACKS / mid / "equivalent-mutants.txt"))
    caught, timeout = lines(out / "caught.txt"), lines(out / "timeout.txt")
    missed = lines(out / "missed.txt")
    err = validate_outcomes(out, caught, timeout, missed)
    if err:
        print(err)
        return 1
    real_missed = [m for m in missed if m not in equivalents]
    killed = len(caught) + len(timeout)
    total = killed + len(real_missed)
    need = 100.0 if critical else 85.0
    score = 100.0 if total == 0 else 100.0 * killed / total
    print(f"module {mid or '(not a module branch)'}: critical={critical}; caught {len(caught)}, "
          f"timeout {len(timeout)}, missed {len(missed)} (approved equivalent {len(missed) - len(real_missed)}); "
          f"score {score:.1f}% (needs {need:.0f}%)")
    if score + 1e-9 < need:
        print("\nSurviving mutants (write tests that kill them, or argue each one equivalent in the report):")
        for m in real_missed:
            print("  -", m)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
