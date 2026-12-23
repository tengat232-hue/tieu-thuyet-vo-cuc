#!/usr/bin/env bash
# M0-19: what can be read from the files without Docker. The live checks are in test-images.sh.
set -euo pipefail
exec python3 - <<'PY'
from __future__ import annotations

import os
import re
import sys
from pathlib import Path

root = Path(os.environ.get("VOCUC_REPO_ROOT") or ".").resolve()
errors: list[str] = []


def fail(msg: str) -> None:
    errors.append(msg)


def read_text(rel: str) -> str:
    p = root / rel
    if not p.is_file():
        fail(f"missing required file: {rel}")
        return ""
    return p.read_text(encoding="utf-8")


def parse_stages(dockerfile: str) -> list[tuple[str, str | None, list[str]]]:
    stages: list[tuple[str, str | None, list[str]]] = []
    cur_img = ""
    cur_alias: str | None = None
    cur_lines: list[str] = []
    for raw in dockerfile.splitlines():
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        m = re.match(r"^FROM\s+(?:--platform=\S+\s+)?(\S+)(?:\s+[Aa][Ss]\s+(\S+))?", line, re.I)
        if m:
            if cur_img:
                stages.append((cur_img, cur_alias, cur_lines))
            cur_img = m.group(1)
            cur_alias = m.group(2).lower() if m.group(2) else None
            cur_lines = []
        elif cur_img:
            cur_lines.append(line)
    if cur_img:
        stages.append((cur_img, cur_alias, cur_lines))
    return stages


def check_digests(rel: str, stages: list[tuple[str, str | None, list[str]]]) -> dict[str, str]:
    aliases: dict[str, str] = {}
    for img, alias, _ in stages:
        if img.lower() == "scratch" or img.lower() in aliases:
            base_img = aliases.get(img.lower(), img)
        else:
            if not re.search(r"@sha256:[0-9a-f]{64}$", img):
                fail(f"{rel}: external FROM image must be pinned by @sha256:<64 hex>: {img}")
            base_img = img
        if alias:
            aliases[alias] = base_img
    return aliases


# The same files must build for arm64 (production) and amd64 (the test site). TARGETARCH, BUILDPLATFORM or
# `node -p process.arch` name no architecture. The justfile is not checked: its recipe targets arm64.
ARCHITECTURE = re.compile(r"(?<![A-Za-z0-9])(?:arm64(?:v8)?|aarch64|amd64|x86_64|x64)(?![A-Za-z0-9])", re.I)


def check_no_architecture(rel: str, dockerfile: str) -> None:
    for number, line in enumerate(dockerfile.splitlines(), 1):
        code = re.sub(r"(^|\s)#(\s.*)?$", "", line) if not line.lstrip().startswith("#") else ""
        m = ARCHITECTURE.search(code)
        if m:
            fail(f"{rel}:{number}: names an architecture ({m.group(0)}); the images must also build for the other one")


def has_non_root_user(lines: list[str]) -> bool:
    users = [re.match(r"^USER\s+(\S+)", l, re.I) for l in lines]
    users = [m.group(1) for m in users if m]
    if not users:
        return False
    last = users[-1].split(":", 1)[0].strip().lower()
    return last not in ("", "0", "root")


# 1. backend/Dockerfile
be = read_text("backend/Dockerfile")
if be:
    check_no_architecture("backend/Dockerfile", be)
    stages = parse_stages(be)
    if len(stages) < 2:
        fail("backend/Dockerfile: must be multi-stage (>= 2 FROM stages)")
    aliases = check_digests("backend/Dockerfile", stages)
    if "cargo-chef" not in be.lower():
        fail("backend/Dockerfile: must use cargo-chef for dependency caching")
    if not re.search(r"SQLX_OFFLINE\s*[= ]\s*[\"']?true[\"']?", be):
        fail("backend/Dockerfile: must set SQLX_OFFLINE=true")
    if re.search(r"(?im)^\s*HEALTHCHECK\b", be):
        fail("backend/Dockerfile: must not define HEALTHCHECK (Compose defines health)")
    if stages:
        final_img, _, final_lines = stages[-1]
        resolved = aliases.get(final_img.lower(), final_img)
        is_distroless = "gcr.io/distroless/cc-debian13:nonroot" in resolved
        is_bookworm = "debian:bookworm-slim" in resolved
        if not (is_distroless or is_bookworm):
            fail(f"backend/Dockerfile: final stage must be distroless nonroot or debian:bookworm-slim, got {resolved}")
        if is_bookworm and not has_non_root_user(final_lines):
            fail("backend/Dockerfile: debian:bookworm-slim final stage must set a non-root USER")
        if not any(re.match(r"^ENTRYPOINT\b", l, re.I) and "vocuc" in l for l in final_lines):
            fail("backend/Dockerfile: final stage must set ENTRYPOINT invoking vocuc")
        if not any("/usr/local/bin" in l for l in final_lines):
            fail("backend/Dockerfile: the binary must be /usr/local/bin/vocuc")

# 2. frontend/Dockerfile
fe = read_text("frontend/Dockerfile")
if fe:
    check_no_architecture("frontend/Dockerfile", fe)
    stages = parse_stages(fe)
    if len(stages) < 2:
        fail("frontend/Dockerfile: must be multi-stage (>= 2 FROM stages)")
    aliases = check_digests("frontend/Dockerfile", stages)
    if "pnpm" not in fe.lower():
        fail("frontend/Dockerfile: must use pnpm build")
    if not re.search(r"NEXT_TELEMETRY_DISABLED\s*[= ]\s*[\"']?1[\"']?", fe):
        fail("frontend/Dockerfile: must set NEXT_TELEMETRY_DISABLED=1")
    for asset in (".next/standalone", ".next/static", "public"):
        if asset not in fe:
            fail(f"frontend/Dockerfile: must copy {asset}")
    if not re.search(r"\b3000\b", fe):
        fail("frontend/Dockerfile: must expose/use port 3000")
    if stages:
        final_img, _, final_lines = stages[-1]
        resolved = aliases.get(final_img.lower(), final_img)
        if not re.search(r"node:[^@\s]*bookworm-slim@sha256:[0-9a-f]{64}$", resolved):
            fail(f"frontend/Dockerfile: final stage must be digest-pinned node:*-bookworm-slim, got {resolved}")
        if not has_non_root_user(final_lines):
            fail("frontend/Dockerfile: final stage must set a non-root USER")
        if not any(re.match(r"^WORKDIR\s+/app\s*$", l, re.I) for l in final_lines):
            fail("frontend/Dockerfile: final stage must set WORKDIR /app")
        if not any(".next/cache" in l for l in final_lines):
            fail("frontend/Dockerfile: final stage must create .next/cache for the runtime user")

# 3. .dockerignore files
for rel in ("backend/.dockerignore", "frontend/.dockerignore"):
    di = read_text(rel)
    if di:
        entries = [l.strip() for l in di.splitlines() if l.strip() and not l.strip().startswith("#")]
        for token, pat in (
            ("target/", r"^(?:\*\*/)?target/?$"),
            ("node_modules/", r"^(?:\*\*/)?node_modules/?$"),
            (".env*", r"^(?:\*\*/)?\.env\*?$"),
            ("legacy/", r"^(?:\*\*/)?legacy/?$"),
        ):
            if not any(re.match(pat, e) for e in entries):
                fail(f"{rel}: must exclude {token}")

# 4. justfile images recipe
jf = read_text("justfile")
if jf:
    m = re.search(r"(?m)^images:.*(?:\n(?:[ \t]+.*|\s*))*", jf)
    if not m:
        fail("justfile: missing images: recipe")
    elif "arm64" not in m.group(0):
        fail("justfile: images recipe must target arm64")

if errors:
    for e in errors:
        print(f"FAIL: {e}", file=sys.stderr)
    sys.exit(1)

print("M0-19 static contract checks ok")
PY
