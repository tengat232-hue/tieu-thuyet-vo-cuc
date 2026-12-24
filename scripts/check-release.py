#!/usr/bin/env python3
"""Fails while a part of the backend is declared but not built (PL-01).

A contract module declares routes and facade functions before anybody builds them; until
then they call `not_built("<module>.<part>")`. A release must not contain such a call.
The source is searched, not the running program, so facade functions are found too.

  python3 scripts/check-release.py [backend/crates]     exit 1 and one line per call
"""
import re
import sys
from pathlib import Path

CALL = re.compile(r"\bnot_built\s*\(")


def unbuilt(crates: Path) -> list[str]:
    found = []
    # Product code of the modules and of the server; `platform` only defines the function.
    for area in ("modules/*/src", "server/src"):
        for path in sorted(p for src in crates.glob(area) for p in src.rglob("*.rs")):
            for number, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
                if CALL.search(line.split("//")[0]):
                    found.append(f"{path}:{number}: {line.strip()}")
    return found


if __name__ == "__main__":
    root = Path(sys.argv[1] if len(sys.argv) > 1 else "backend/crates")
    if not (root / "server/src").is_dir():
        sys.exit(f"no backend crates in {root}: run from the repository root")
    calls = unbuilt(root)
    print("\n".join(calls) or "release check ok: every declared part is built")
    sys.exit(1 if calls else 0)
