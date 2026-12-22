# Tiểu Thuyết Vô Cực (Infinite Novel)

Vietnamese novel reading & publishing platform. **Design-first rebuild (v2)** — this repository currently holds the design documents; code starts only after owner approval of each phase.

> **AI agents: start with [AGENTS.md](AGENTS.md)**, then [work/BOARD.md](work/BOARD.md) for the current state and the next module.

## Goal

- A fast, beautiful reading platform for Vietnamese novels, with publishing tools for authors.
- **Free first, monetize later** (no coins/VIP in v1; designed in DOMAIN §6, built later behind a feature flag).
- Serve **1,000 concurrent users** on a single, shared **Oracle VPS ARM: 3 cores / 16 GB RAM / 136 GB disk** (≈ 9.7 GB RAM free; project budget ≈ 6 GB — see [docs/DEPLOYMENT.md](docs/DEPLOYMENT.md)).
- Architecture must be **inheritable and scalable**: new developers/agents can take over mechanically; the system grows beyond one VPS without a rewrite (stateless services, ports & adapters).

## Roles

| Role | Capabilities |
|---|---|
| Reader | Read, paragraph comments, ratings, bookshelf, follows |
| Author | Author Studio: publish chapters, schedule, stats |
| Staff | Moderation queue, reports, support — limited capability bundles, every action audited |
| Admin | Policy dashboard: users, staff permissions, rankings config, audit log |

## Stack (decided)

v2 is designed **from scratch**; the v1 code in `legacy/v1-backend/` is reference only. Every choice and its reasons: [docs/DECISIONS.md](docs/DECISIONS.md).

- **Architecture:** modular monolith — one Rust binary (`serve` / `worker` / `cli`) split into business modules, plus one Next.js app.
- **Backend:** Rust (Axum + Tokio + SQLx), server-side sessions, capability-based permissions, OpenAPI contract at `/api/v1` (same origin).
- **Frontend:** Next.js App Router + TypeScript + Tailwind, design system from Figma (gold / white / sea-blue), phone + laptop.
- **Data:** PostgreSQL only (data, job queue, search, rankings) — no Redis in v1 (planned for later, ADR-027); media on disk behind a storage port (Cloudflare R2 later, config-only).
- **Deploy:** Docker Compose behind the host's existing nginx and Cloudflare CDN (free plan, from launch; needs a real domain), ARM64 images built in CI, 100% environment-based config.

## Restrictions (non-negotiable)

1. **Design before code.** Every screen has an approved Figma design first. No code without owner approval at each gate.
2. **Micro-modules.** Work is split into the smallest independently testable units (one function / endpoint / component; at most 6 files inside one module, tests excluded).
3. **No test pass = not done.** Every module ships with automated tests and a `.md` report; no merge on red.
4. **Ports & adapters.** No direct calls to external systems (DB, storage, cache, search, payment, AI) outside adapters. Replaceability is a requirement, not a nice-to-have.
5. **Security by checklist.** Every endpoint declares auth, capability, rate-limit class, max payload, audit need. Anti-scraping and anti-abuse limits are built into v1.
6. **Resource budget.** Every decision must fit the project's share of the VPS — 2.7 ARM cores / ≈ 6 GB RAM / 136 GB disk — at 1,000 concurrent users. Cache aggressively; text-first; compressed covers.
7. **Language:** project artifacts (code, docs, commits, reports) in English; website UI and content in Vietnamese.
8. **No secrets in Git.** Configuration only via environment variables; `.env.example` documents every variable.

## Demands / quality bar

- Premium editorial frontend: one design language, tokens, disciplined motion (3 signature moments, reader page near-motionless), 60fps, reduced-motion respected.
- SEO-first rendering (ISR/SSR), chapter page first-party JS < 50 KB gzipped on top of the Next.js runtime, p95 chapter load < 800 ms under load test.
- Capability-based RBAC + full audit log for staff/admin.
- Backups off-site with a restore drill before launch.

## Documents

- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) — **start here**: system overview, flows, capacity, caching, search & ranking, scale-out path, document map.
- [docs/DECISIONS.md](docs/DECISIONS.md) — architecture decisions (ADR-001…024) with alternatives and reasons.
- [docs/DOMAIN.md](docs/DOMAIN.md) — business modules, lifecycles, capabilities, business rules.
- [docs/DATA-MODEL.md](docs/DATA-MODEL.md) — PostgreSQL schema and table ownership.
- [docs/API.md](docs/API.md) — endpoint catalogue with access, rate limits, cache policy.
- [docs/BACKEND.md](docs/BACKEND.md) — Rust workspace, module template, request pipeline, jobs, configuration.
- [docs/FRONTEND-ARCHITECTURE.md](docs/FRONTEND-ARCHITECTURE.md) — Next.js structure, rendering, data access, state, auth.
- [docs/INTEGRATION.md](docs/INTEGRATION.md) — how modules connect: facades, events, contracts, integration tests.
- [docs/SECURITY.md](docs/SECURITY.md) — threats, controls, privacy.
- [docs/REQUIREMENTS.md](docs/REQUIREMENTS.md) — owner requirements (what).
- [docs/DESIGN-DIRECTION.md](docs/DESIGN-DIRECTION.md) — approved Infinity Orbit design and screens (`prototypes/`).
- [docs/ROADMAP.md](docs/ROADMAP.md) — build order: walking skeleton (M0), MVP scope (Release 1), later releases.
- [docs/FRONTEND-PLAN.md](docs/FRONTEND-PLAN.md) — design language, skill map, per-screen technique/animation plan, render logic.
- [docs/frontend/](docs/frontend/) — detailed frontend design specs: tokens, components, screens & wireframes, chapter reader, Vietnamese copy & states.
- [docs/DEPLOYMENT.md](docs/DEPLOYMENT.md) — the real production machine, nginx integration, resource budget, build/deploy pipeline, host tuning, backups, schedule, test site.
- [docs/WORKFLOW.md](docs/WORKFLOW.md) — working rules for AI agents: phases, approval gates, micro-module loop, test strategy, report template, Git rules.
- [docs/architecture-diagram.svg](docs/architecture-diagram.svg) — overall picture.
- [reports/](reports/) — phase and module reports (start: [00-backend-audit.md](reports/00-backend-audit.md)).

**Site:** https://thuvienvocuc.duckdns.org (production server, not indexed until launch). Tests run in GitHub CI and on a separate test site, never on this server ([DEPLOYMENT.md §13](docs/DEPLOYMENT.md)). A real domain behind Cloudflare comes later.

## Repository layout

```
backend/    v2 Rust workspace (created by M0-02)
frontend/   v2 Next.js app (created by M0-13)
deploy/     Compose, nginx, env.example (added by later M0 modules)
legacy/     v1 code, reference only (ADR-022)
docs/       design, architecture, decisions
work/       module board, specs, templates (agents start at AGENTS.md)
prototypes/ approved design prototypes
reports/    module reports
scripts/    repository checks (scripts/check-layout.sh)
```

## Roadmap

Details: [docs/ROADMAP.md](docs/ROADMAP.md).

- **Phase 0** — System architecture designed from scratch — **awaiting owner approval**
- **Phase 0.5 — Walking skeleton (M0)**: one story + chapter page end-to-end on the test site, load-tested in the first weeks (in parallel with Phase 1)
- **Phase 1** — Screen designs for the **MVP** (who produces them: open decision)
- **Phase 2** — Screen ↔ API mapping
- **Phase 3** — Split the MVP into micro-modules ([work/BOARD.md](work/BOARD.md))
- **Phase 4** — Build module by module: spec → test first → code → test → report → PASS
- **Phase 5–6** — Integration + 1,000-concurrent load test → **Release 1 (MVP)** on the production domain
- **Later** — Release 2+: deferred features, then monetization and mobile app

## Development

Local stack and command contract (M0-25, ADR-037):

```bash
cp .env.dev.example .env.dev   # local-only defaults
just setup                     # pinned toolchains + dependencies (skips missing parts)
just up                        # PostgreSQL 18 (127.0.0.1:55432) + Mailpit (UI 127.0.0.1:58025)
just test                      # backend + frontend tests (skip lines while parts are absent)
just check                     # fmt/clippy/lint/typecheck/drift (same skip rule)
just down                      # stop containers, keep the database volume
```

`VOCUC_DATABASE_URL` for local integration tests is documented in
`.env.dev.example`. Run-for-real check: `bash scripts/tests/test-dev-stack.sh`.
