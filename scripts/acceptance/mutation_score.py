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
    if not (out / "outcomes.json").is_file() and not (caught or missed or timeout):
        print(f"no mutation results in {out}: cargo-mutants did not run to completion")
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
