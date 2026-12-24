#!/usr/bin/env python3
"""Mutation score gate (ADR-047, enforced by ADR-048), one for both languages.

  mutation_score.py rust <mutants.out dir> --exit-code N --branch NAME
  mutation_score.py rust-parts <dir> --planned N --branch NAME
  mutation_score.py typescript <mutation.json> --log <stryker.log> --exit-code N --branch NAME

--exit-code is the exit code of cargo-mutants or Stryker, --branch the head
branch of the pull request.

rust-parts judges a run that was divided with `cargo mutants --shard`: <dir> has
one folder per part, each with mutants.out/ and a file exit-code. --planned is
the number of mutants of the whole change, counted before it was divided, so a
part that is missing or was stopped cannot go unnoticed.

Score = (caught + timeout) / (caught + timeout + missed - approved equivalents).
Critical modules (pack.json "critical": true) and any branch that is not a
module branch need 100%; other modules need 85%. Approved equivalent mutants
are listed, one exact line as this script prints it, in
acceptance/packs/<ID>/equivalent-mutants.txt; only the chief engineer adds
lines there, after reading the coder's argument in the report.

A score counts only for a complete run: every planned mutant is judged and the
exit code is the one the tool gives for exactly these results. A change without
anything to mutate passes.

Formats and exit codes were read from the sources of cargo-mutants 27.1.0
(exit_code.rs, in_diff.rs, lab.rs, output.rs) and StrykerJS 9.6.1
(instrumenter.ts, 3-dry-run-executor.ts, mutation-test-report-helper.ts).
"""
from __future__ import annotations

import argparse
import json
import re
import sys
from pathlib import Path
from typing import NamedTuple

sys.path.insert(0, str(Path(__file__).resolve().parent))
from packs import PACKS, branch_module  # noqa: E402


class GateError(Exception):
    """The run gives no result that can be scored: the gate fails."""


class Run(NamedTuple):
    caught: int
    timeout: int
    missed: list[str]
    not_counted: int  # does not compile, or switched off in the source


def lines(p: Path) -> list[str]:
    return [x.strip() for x in p.read_text(encoding="utf-8").splitlines() if x.strip()] if p.is_file() else []


def load_json(p: Path, kind: type):
    if not p.is_file():
        raise GateError(f"no mutation results: {p} is missing, so the tool did not run to completion")
    try:
        data = json.loads(p.read_text(encoding="utf-8"))
    except (OSError, ValueError) as exc:
        raise GateError(f"invalid {p.name} in {p.parent}: {exc}")
    if not isinstance(data, kind):
        raise GateError(f"invalid {p.name} in {p.parent}: expected a JSON {kind.__name__}")
    return data


def check_complete(planned: int, judged: int, exit_code: int, expected: int) -> None:
    if judged != planned:
        raise GateError(f"partial result: {judged} of {planned} planned mutants were judged (tool exit code {exit_code})")
    if exit_code != expected:
        raise GateError(f"the tool did not run to completion: exit code {exit_code}, but these results give {expected}")


def check_baseline(out: Path, outcomes: list) -> None:
    baseline = [e for e in outcomes if isinstance(e, dict) and e.get("scenario") == "Baseline"]
    if not baseline:
        raise GateError(f"no baseline in {out / 'outcomes.json'}: cargo-mutants did not run to completion")
    for entry in baseline:
        if entry.get("summary") == "Success":
            continue
        phases = [
            f"{p.get('phase')}={p.get('process_status')}"
            for p in entry.get("phase_results", [])
            if isinstance(p, dict) and p.get("process_status") != "Success"
        ]
        detail = f" ({', '.join(phases)})" if phases else ""
        log_path = entry.get("log_path")
        log_note = f"; see {out / log_path}" if isinstance(log_path, str) else ""
        raise GateError(f"baseline failed in {out / 'outcomes.json'}: summary={entry.get('summary')!r}{detail}"
                        f": cargo-mutants did not run to completion{log_note}")


def read_rust(out: Path, exit_code: int) -> Run | None:
    """The results of cargo-mutants; None when there was nothing to mutate."""
    if not out.exists() and exit_code == 0:
        # --in-diff matched no mutant: exit 0 before mutants.out is created.
        return None
    planned = len(load_json(out / "mutants.json", list))
    if planned == 0 and exit_code == 0:
        return None
    data = load_json(out / "outcomes.json", dict)
    outcomes = data.get("outcomes")
    if not isinstance(outcomes, list):
        raise GateError(f"invalid outcomes.json in {out}: expected 'outcomes' list")
    check_baseline(out, outcomes)
    found = {key: lines(out / f"{key}.txt") for key in ("caught", "timeout", "missed", "unviable")}
    for key, items in found.items():
        if data.get(key) != len(items):
            raise GateError(f"inconsistent mutation results in {out}: outcomes.json reports {key}={data.get(key)} "
                            f"but {key}.txt has {len(items)} lines")
    check_complete(planned, sum(len(items) for items in found.values()), exit_code,
                   expected=3 if found["timeout"] else 2 if found["missed"] else 0)
    return Run(len(found["caught"]), len(found["timeout"]), found["missed"], len(found["unviable"]))


def read_rust_parts(root: Path, planned: int) -> Run | None:
    """The results of all parts of a divided run; None when there was nothing to mutate."""
    whole = Run(0, 0, [], 0)
    for out in sorted(root.rglob("mutants.out")):
        if not (out.parent / "exit-code").is_file():
            raise GateError(f"{out.parent.name} did not run to completion: it has no exit code")
    for code in sorted(root.rglob("exit-code")):
        try:
            part = read_rust(code.parent / "mutants.out", int(code.read_text(encoding="utf-8")))
        except (GateError, ValueError) as exc:
            raise GateError(f"{code.parent.name}: {exc}")
        if part:
            whole = Run(*(a + b for a, b in zip(whole, part)))
    judged = whole.caught + whole.timeout + len(whole.missed) + whole.not_counted
    if judged != planned:
        raise GateError(f"partial result: {judged} of {planned} planned mutants were judged in all parts together")
    return whole if planned else None


def stryker_line(name: str, mutant: dict) -> str:
    # The end is part of the name: `a && b` and `a` start at the same place and
    # can both become `true`, but only one of them may be equivalent.
    start, end = mutant["location"]["start"], mutant["location"]["end"]
    return (f"{name}:{start['line']}:{start['column']}-{end['line']}:{end['column']}: "
            f"{mutant['mutatorName']} -> {json.dumps(mutant.get('replacement'), ensure_ascii=False)}")


def read_typescript(report: Path, log: Path, exit_code: int) -> Run | None:
    """The results of Stryker; None when there was nothing to mutate."""
    # The report is written once, at the end, and does not say how many mutants
    # were planned. The log does.
    text = log.read_text(encoding="utf-8", errors="replace") if log.is_file() else ""
    counts = re.findall(r"Instrumented (\d+) source file\(s\) with (\d+) mutant\(s\)", text)
    if len(counts) != 1:
        raise GateError(f"no mutation results: {log} does not say how many mutants were planned "
                        f"(Stryker exit code {exit_code})")
    files, planned = int(counts[0][0]), int(counts[0][1])
    if files == 0:
        raise GateError("Stryker found none of the changed files")
    if planned == 0 and exit_code == 1 and not report.exists() and "No tests were executed" in text:
        # No test loads the changed files, for example files with only types.
        # Stryker calls that an error, but there was nothing to mutate.
        return None
    if not report.is_file():
        raise GateError(f"no mutation results: {report} is missing ({planned} mutants planned, Stryker exit code "
                        f"{exit_code}). Stryker stopped early, or no test imports the changed files; see its log")
    data = load_json(report, dict)
    status: dict[str, int] = {}
    missed = []
    try:
        for name, entry in data["files"].items():
            for m in entry["mutants"]:
                status[m["status"]] = status.get(m["status"], 0) + 1
                if m["status"] in ("Survived", "NoCoverage"):
                    missed.append(stryker_line(name, m))
        limit = data["thresholds"].get("break")
    except (AttributeError, KeyError, TypeError) as exc:
        raise GateError(f"invalid {report.name} in {report.parent}: {exc!r}")
    caught, timeout = status.get("Killed", 0), status.get("Timeout", 0)
    not_counted = sum(status.get(s, 0) for s in ("CompileError", "RuntimeError", "Ignored"))
    valid = caught + timeout + len(missed)
    low = limit is not None and valid > 0 and (caught + timeout) / valid * 100 < limit
    check_complete(planned, valid + not_counted, exit_code, expected=1 if low else 0)
    return Run(caught, timeout, missed, not_counted) if planned else None


def judge(run: Run, branch: str) -> int:
    mid = branch_module(branch)
    critical, equivalents = True, set()
    if mid:
        pj = PACKS / mid / "pack.json"
        if pj.is_file():
            critical = bool(json.loads(pj.read_text(encoding="utf-8")).get("critical", False))
        equivalents = set(lines(PACKS / mid / "equivalent-mutants.txt"))
    real_missed = [m for m in run.missed if m not in equivalents]
    killed = run.caught + run.timeout
    total = killed + len(real_missed)
    need = 100.0 if critical else 85.0
    score = 100.0 if total == 0 else 100.0 * killed / total
    print(f"module {mid or '(not a module branch)'}: critical={critical}; caught {run.caught}, "
          f"timeout {run.timeout}, missed {len(run.missed)} "
          f"(approved equivalent {len(run.missed) - len(real_missed)}), not counted {run.not_counted}; "
          f"score {score:.1f}% (needs {need:.0f}%)")
    if real_missed:
        print("\nSurviving mutants (write tests that kill them, or argue each one equivalent in the report):")
        for m in real_missed:
            print("  -", m)
    return 1 if score + 1e-9 < need else 0


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description="Mutation score gate (ADR-047, ADR-048)")
    parser.add_argument("language", choices=("rust", "rust-parts", "typescript"))
    parser.add_argument("results", type=Path, help="mutants.out directory, directory of the parts, or Stryker's mutation.json")
    parser.add_argument("--log", type=Path, help="Stryker's log file (typescript only)")
    parser.add_argument("--exit-code", type=int)
    parser.add_argument("--planned", type=int, help="mutants of the whole change (rust-parts only)")
    parser.add_argument("--branch", required=True)
    args = parser.parse_args(argv)
    if (args.language == "typescript") != (args.log is not None):
        parser.error("--log is needed for typescript, and only there")
    if (args.language == "rust-parts") != (args.planned is not None):
        parser.error("--planned is needed for rust-parts, and only there")
    if (args.language == "rust-parts") != (args.exit_code is None):
        parser.error("--exit-code is needed, except for rust-parts")
    try:
        if args.language == "rust-parts":
            run = read_rust_parts(args.results, args.planned)
        elif args.language == "rust":
            run = read_rust(args.results, args.exit_code)
        else:
            run = read_typescript(args.results, args.log, args.exit_code)
    except GateError as exc:
        print(f"mutation gate failed: {exc}")
        return 1
    if run is None:
        print("mutation gate passed: nothing to mutate in this change")
        return 0
    return judge(run, args.branch)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
