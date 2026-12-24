"""Throwaway: break the trial implementation in one way at a time; the pack must notice each."""
import pathlib, subprocess, sys
F = pathlib.Path("frontend"); U = "src/components/ui/"
def night(s): 
    head, tail = s.split('"night"'); return head + '"night"' + tail.replace("--c-line-input: #74828a", "--c-line-input: #333c42")
CASES = {
 "sepia grey too light": ("ui", "src/styles/tokens.css", lambda s: s.replace("#5c4b37", "#a89878")),
 "night borders invisible": ("ui", "src/styles/tokens.css", night),
 "window not modal": ("ui", U+"Dialog.tsx", lambda s: s.replace("showModal()", "show()")),
 "page behind scrolls": ("ui", "src/app/globals.css", lambda s: s.replace("overflow: hidden", "color: inherit")),
 "arrows stop at the end": ("ui", U+"Tabs.tsx", lambda s: s.replace("(next + tabs.length) % tabs.length", "Math.min(Math.max(next, 0), tabs.length - 1)")),
 "double click loads twice": ("ui", U+"LoadMore.tsx", lambda s: s.replace("if (running.current) return;", "").replace("loading={loading} ", "")),
 "motion not reduced": ("ui", "src/app/globals.css", lambda s: s.replace("animation: none !important;", "")),
 "small filter": ("ui", U+"Chip.tsx", lambda s: s.replace("min-h-11", "min-h-8")),
 "error not announced": ("ui", U+"control.tsx", lambda s: s.replace('"aria-describedby": error || hint', '"aria-describedby": hint')),
 "error message quiet": ("ui", U+"Toast.tsx", lambda s: s.replace('role="alert"', 'role="status"')),
 "count without a name": ("ui", U+"Badge.tsx", lambda s: s.replace("{`${count} ${label}`}", "{count}")),
 "unplanned request passes": ("api", "src/test/api.ts", lambda s: s.replace("missing.length > 0", "missing.length > 9")),
 "untyped answers": ("api", "src/test/api.ts", lambda s: s.replace("[R in Route]?: Answer<R> | Handler<R>", "[R in Route]?: object")),
}
missed = []
for name, (kind, file, change) in CASES.items():
    p = F / file; good = p.read_text(); bad = change(good)
    if bad == good: sys.exit(f"nothing changed: {name}")
    p.write_text(bad)
    cmd = ["pnpm","exec","playwright","test","--config","e2e-ui/ui.config.ts","--project=phone-360","--reporter=line","-x"] if kind == "ui" else ["pnpm","exec","vitest","run","src/acceptance_fe_01_api.test.ts"]
    r = subprocess.run(cmd, cwd=F, capture_output=True, text=True); p.write_text(good)
    err = next((l.strip() for l in (r.stdout + r.stderr).splitlines() if "Error:" in l), "")
    print(("caught " if r.returncode else "MISSED ") + name, "|", err[:160], flush=True)
    if not r.returncode: missed.append(name)
sys.exit(1 if missed else 0)
