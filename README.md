# Tiểu Thuyết Vô Cực (Infinite Novel)

Vietnamese novel reading & publishing platform. **Design-first rebuild (v2)** — this repository currently holds the design documents; code starts only after owner approval of each phase.

## Goal

- A fast, beautiful reading platform for Vietnamese novels, with publishing tools for authors.
- **Free first, monetize later** (no coins/VIP in v1; schema and feature flags reserved).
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

- **Backend:** Rust (Axum + Tokio + SQLx), reusing the existing v1 backend after audit. OpenAPI `/api/v1`.
- **Frontend:** Next.js + TypeScript + Tailwind, design system from Figma (gold / white / sea-blue), phone + laptop.
- **Data:** PostgreSQL 16, Redis, S3-compatible object storage (local now → Cloudflare R2 later, config-only).
- **Deploy:** Docker Compose behind the host's existing nginx and Cloudflare CDN (free plan, from launch; needs a real domain), ARM64 images built in CI, 100% environment-based config.

## Restrictions (non-negotiable)

1. **Design before code.** Every screen has an approved Figma design first. No code without owner approval at each gate.
2. **Micro-modules.** Work is split into the smallest independently testable units (one function / endpoint / component; at most 1 file per layer and 6 files total, tests excluded).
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

- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) — system architecture, capacity plan, replaceability matrix, security tiers, search & ranking algorithms, scale-out path.
- [docs/FRONTEND-PLAN.md](docs/FRONTEND-PLAN.md) — design language, skill map, per-screen technique/animation plan, render logic.
- [docs/frontend/](docs/frontend/) — detailed frontend design specs: tokens, components, screens & wireframes, chapter reader, Vietnamese copy & states.
- [docs/DEPLOYMENT.md](docs/DEPLOYMENT.md) — the real production machine, nginx integration, resource budget, build/deploy pipeline, host tuning, backups, schedule, test site.
- [docs/WORKFLOW.md](docs/WORKFLOW.md) — working rules for AI agents: phases, approval gates, micro-module loop, test strategy, report template, Git rules.
- [docs/architecture-diagram.svg](docs/architecture-diagram.svg) — overall picture.
- [reports/](reports/) — phase and module reports (start: [00-backend-audit.md](reports/00-backend-audit.md)).

**Test site:** https://thuvienvocuc.duckdns.org (staging, not indexed; see [DEPLOYMENT.md §13](docs/DEPLOYMENT.md)). Production will use a real domain behind Cloudflare.

## Roadmap

0. Audit existing Rust backend (keep / fix / add / drop) — v1 backend code is in `backend/` (6 crates: common, domain, ports, adapters, app, api); architecture-level audit done: [reports/00-backend-audit.md](reports/00-backend-audit.md)
1. Finish Figma designs (story detail, reader, studio, staff, admin)
2. Frontend architecture + API contract
3. Split into micro-modules (`MODULES.md`)
4. Build module by module: spec → test first → code → test → report → PASS
5. Integration + 1,000-concurrent load test
6. Deploy on Oracle VPS
