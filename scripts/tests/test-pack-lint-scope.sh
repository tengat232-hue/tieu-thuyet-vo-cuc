#!/usr/bin/env bash
# pack_lint.py: a "File scope" may not name a path that the guard rejects.
# Runs the real linter and the real guard.py on small temporary repo trees.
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

TOOLS = Path("scripts/acceptance").resolve()
FILE = "scripts/tests/test-new.sh"


def lint(scope: str, allowed: tuple = (), ships: tuple = (), done: bool = False) -> tuple[int, str]:
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        tools, pack = root / "scripts/acceptance", root / "acceptance/packs/M9-01"
        for d in (tools, pack, root / "work/specs", root / "work/done"):
            d.mkdir(parents=True)
        for name in ("pack_lint.py", "guard.py", "packs.py"):
            shutil.copy(TOOLS / name, tools / name)
        (pack / "t.sh").write_text("exit 0\n", encoding="utf-8")
        (pack / "pack.json").write_text(json.dumps({
            "module": "M9-01", "critical": False, "written_by": "test", "tests": ["t"],
            "files": [{"src": "t.sh", "dest": d} for d in ships],
            "suites": [{"runner": "script", "script": "t.sh"}],
            "allowed_protected_paths": list(allowed),
        }), encoding="utf-8")
        (root / "work/specs/M9-01.md").write_text(
            "# M9-01\n\n## What to provide\n`docs/not-in-scope.md`\n\n"
            f"## File scope\n{scope}\n\n## Out of scope\n`.github/**`\n", encoding="utf-8")
        if done:
            (root / "work/done/M9-01.md").write_text("M9-01\n", encoding="utf-8")
        p = subprocess.run([sys.executable, str(tools / "pack_lint.py")], text=True, capture_output=True)
        return p.returncode, p.stdout + p.stderr


def rejected(name: str, path: str, *args, **kw) -> None:
    code, out = lint(*args, **kw)
    assert code == 1 and out.count("ERROR") == 1, f"{name}: expected exactly one error\n{out}"
    for part in ("M9-01", f"`{path}`", "files[].dest", "allowed_protected_paths", "out of the File scope"):
        assert part in out, f"{name}: the message does not say {part!r}\n{out}"
    print("PASS:", name)


def accepted(name: str, *args, **kw) -> None:
    code, out = lint(*args, **kw)
    assert code == 0 and "0 error(s), 0 warning(s)" in out, f"{name}: expected a clean run\n{out}"
    print("PASS:", name)


rejected("mismatch", FILE, f"`src/a.rs`, `{FILE}`")
rejected("mismatch_with_note", "justfile", "`src/a.rs`, `justfile` (`images` recipe)")
rejected("mismatch_directory", "docs/", "`docs/`")
rejected("mismatch_directory_without_slash", "docs", "`docs`")
rejected("mismatch_glob", "testdata/**", "`testdata/**`")
rejected("mismatch_in_braces", "backend/deny.toml", "`backend/{Cargo.toml (the `x` line), deny.toml}`")
rejected("mismatch_after_exclusion", "justfile", "Not `docs/**`. `justfile`")
rejected("mismatch_after_a_path_with_not", "justfile", "`src/not-found.tsx`, `justfile`")
rejected("other_allowed_path_does_not_help", FILE, f"`{FILE}`, `justfile`", allowed=("justfile",))
rejected("done_file_of_another_module", "work/done/M9-02.md", "`work/done/M9-02.md`")

accepted("fixed_by_shipping", f"`{FILE}`", ships=(FILE,))
accepted("fixed_by_allowing", f"`{FILE}`", allowed=(FILE,))
accepted("fixed_by_taking_it_out", "`src/a.rs`")
accepted("own_done_file", "`work/done/M9-01.md`, `reports/M9-01.md`")
accepted("excluded_path", "`src/a.rs`. Not `.github/**` (see above).")
accepted("excluded_mid_sentence", "`src/**`, but not `docs/a.md`")
accepted("path_in_a_note", "`src/a.rs` (its rules are in `docs/a.md`)")
accepted("unprotected_paths", "`src/app/(public)/[id]/**`, `src/{a.rs, b/c.rs}`, `load/`")
accepted("finished_module", f"`{FILE}`", done=True)
print("ALL PASS")
PY
