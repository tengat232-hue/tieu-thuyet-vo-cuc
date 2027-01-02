# Frontend Architecture

Status: DRAFT for owner approval. How the Next.js application is built. The visual and UX design lives in [FRONTEND-PLAN.md](FRONTEND-PLAN.md) and [frontend/](frontend/) (tokens, components, screens, reader, copy); this document covers structure, data flow, rendering, state, auth and performance. Stack decision: ADR-004.

## 1. Project layout

```
frontend/
├── package.json            pnpm; Next.js, React, TypeScript (strict), Tailwind CSS 4
├── next.config.ts          standalone output, custom image loader, prefetch defaults
├── proxy.ts                route guard for logged-in areas (cookie presence only)
├── openapi/                generated TypeScript types from backend/openapi.json (do not edit)
└── src/
    ├── app/
    │   ├── (public)/               ReaderShell: header, footer, bottom nav
    │   │   ├── page.tsx                         / (home)
    │   │   ├── the-loai/ · the-loai/[genre]/ · the/[tag]/
    │   │   ├── bang-xep-hang/ · moi-cap-nhat/ · tim-kiem/
    │   │   ├── truyen/[story]/                  story detail
    │   │   └── tac-gia/[author]/
    │   ├── (reader)/truyen/[story]/[chapter]/   ChapterShell (no header/footer); segment = chuong-{n}
    │   ├── (auth)/ dang-nhap · dang-ky · quen-mat-khau · dat-lai-mat-khau · xac-minh-email
    │   ├── (account)/ tu-sach · tai-khoan · thong-bao          client-rendered
    │   ├── studio/ …                                            client-rendered
    │   ├── kiem-duyet/ …                                        client-rendered
    │   ├── quan-tri/ …                                          client-rendered
    │   ├── api/revalidate/route.ts          revalidation webhook (shared secret, internal only)
    │   ├── sitemap.ts · robots.ts · not-found.tsx · error.tsx
    ├── components/ui/          primitives (02-COMPONENTS A)
    ├── components/layout/      shells, header, bottom nav, footer
    ├── components/domain/      StoryGrid, ChapterContent, CommentThread …
    ├── lib/api/                server client + browser client (§3)
    ├── lib/auth/               session hint, CSRF, capability helpers
    ├── lib/format/             vi-VN numbers, dates, relative time (05-COPY §2)
    ├── lib/blocks/             block document → React (chapter rendering, ADR-008)
    ├── i18n/vi.ts              UI dictionary (keys → Vietnamese)
    └── styles/tokens.css       CSS variables from Figma tokens (01-TOKENS)
```

URLs follow 03-SCREENS §1 (Vietnamese, no diacritics).

## 2. Rendering per route

| Route group | Mode | Revalidation | Personal data |
|---|---|---|---|
| Home, genre, tag, rankings, latest | ISR | 60 s + tags | none in HTML; "Đọc tiếp" island for logged-in users |
| Story detail | ISR | 300 s + tag `story:{storyId}` | one island call: `GET /me/story-state/{id}` |
| Chapter reader | ISR | on demand only (tags `chapter:{chapterId}`, `story-chapters:{storyId}`) | progress, comment counts loaded after paint |
| Search | dynamic (server-rendered per query) | `pub-30` from API | none |
| Auth pages | static shell + client form | — | — |
| Account, Studio, Staff, Admin | client-rendered behind auth | — | all |

### 2.1 Caching model

*Decided by the chief engineer, 2026-12-22, for the pinned Next.js 16.5.3. "Measured" refers to [this CI run](https://github.com/tengat232-hue/tieu-thuyet-vo-cuc/actions/runs/51126067167).*

`cacheComponents` stays **off**. Public pages use ISR with `generateStaticParams` returning `[]`, and `cachePage()` attaches the id tags after the fetch (M0-15).

| | ISR with `cachePage()` (chosen) | Cache Components |
|---|---|---|
| Id tags known only after the fetch | works (measured) | works (measured) |
| `dynamic = "force-dynamic"` in the revalidation route (M0-17) | works | build fails (measured) |
| Build without a running API | works (measured) | needs placeholder parameters (documented) |
| A missing page answers 404 | yes (measured) | yes in our test, but only while nothing streams (documented) |

- **Trade-off:** `cachePage()` relies on `unstable_cache`, and the Next.js documentation says the next major version turns Cache Components on everywhere. Only `src/lib/cache-page.ts` and the `generateStaticParams` lines would change then: `cachePage` becomes `cacheTag` + `cacheLife`.
- **Change our mind when** we upgrade to the next major version, or a public page needs a cached part and a per-request part in one response.
- After `revalidateTag(tag, { expire: 0 })` the next request waits for a fresh render; 50 simultaneous requests caused one render (measured). If the API is down at that moment the answer is 500, not the old page (measured), so nginx must serve its own copy (M0-21).

Revalidation: the worker calls `POST /api/revalidate` with `{tags: [...]}` and the shared secret; the handler calls `revalidateTag` for each (BACKEND §5).

Sitemaps: `sitemap.ts` produces a sitemap index split by 10,000 stories; chapter URLs listed per story. Staff/Studio/Admin and the test site are `noindex`.

## 3. Data access

| Where | Client | Base URL | Cookies |
|---|---|---|---|
| Server components (ISR pages) | `serverApi` | `http://api:8080/api/v1` (internal Docker network) | **never** forwarded — cached pages must be identical for everyone |
| Browser (islands, client pages) | `browserApi` | `/api/v1` (same origin) | sent automatically; adds `X-CSRF-Token` on unsafe methods |

- Both clients are thin wrappers over `fetch`, typed by the generated OpenAPI types; no hand-written response shapes.
- Errors are mapped from `error.code` to the dictionary (`i18n/vi.ts`); unknown codes fall back to the generic message with the request ID.
- Pages carry id-based tags from `src/lib/cache-tags.ts` (`story:{id}`, `genre:{id}`, `rankings:{kind}`, …), the list shared with the backend (INTEGRATION §8.3), so revalidation is precise and survives slug changes.

## 4. State management

| Area | Approach | Why |
|---|---|---|
| Public pages | server data only; tiny hooks with `fetch` for islands | keeps the reader under its JS budget |
| Account, Studio, Staff, Admin | TanStack Query (cache, retries, optimistic updates), React Hook Form + Zod for forms | app-like areas; loaded only in these route groups |
| Reader settings | `localStorage` + inline head script before paint (04-READER §3); synced to account when logged in | no theme flash |
| Guest progress & library | `localStorage`, merged on login (`POST /me/progress/merge`) | |
| Global client state | none beyond the above (no Redux/Zustand) | fewer dependencies |

## 5. Authentication in the frontend

- The session cookie is HttpOnly (ADR-006); JavaScript sees only the hint cookie `vc_li=1`.
- **Guests make no personal API calls**: islands check `vc_li` first (ARCHITECTURE §6.1 rule 4).
- `/tu-sach` is open to guests: their shelf lives in the browser (UI-06), and nothing personal is asked. `AppShell` lets guests in only at its `guestPaths` (FE-02).
- `proxy.ts` (OP-03) redirects requests for `/tai-khoan`, `/thong-bao`, `/studio`, `/kiem-duyet`, `/quan-tri` to `/dang-nhap?tiep=<path>` when `vc_li` is absent. Real authorization is always the API's (401/403 → login page or 403 page).
- On app load in protected areas, `GET /me` provides capabilities for `CapabilityGate` and the role badge.
- CSRF: `GET /auth/csrf` once per tab when needed; the browser client attaches the token.

## 6. Editor (Studio)

Tiptap (ProseMirror) restricted to the block schema of ADR-008: paragraph, heading, quote, scene break, bold, italic. Each block node carries its stable `id` attribute; pasted content is converted to these blocks only. Autosave sends the whole block document with `If-Match` (API.md §1); a local draft in IndexedDB protects against lost connections. Loaded only on editor routes.

## 7. Performance rules

| Rule | Detail |
|---|---|
| Prefetch | `AppLink` wrapper defaults to `prefetch={false}`; hover/touch prefetch on cards; reader prefetches only the next chapter at 70% (ARCHITECTURE §6.1 rule 2) |
| JS budget | chapter page first-party JS < 50 KB gzipped on top of the framework runtime; story page < 80 KB; checked in CI from the build report |
| Images | custom loader picks pre-generated WebP s/m/l (ADR-014); Next.js runtime image optimization disabled |
| Fonts | self-hosted, Vietnamese subsets, `font-display: swap`, `size-adjust` fallbacks; Noto Serif only on the reader |
| Heavy libraries | Tiptap, TanStack Query, charts, form libraries load only in Studio/Staff/Admin route groups |
| Streaming | slow sections (comments, recommendations) stream behind skeletons |
| Failures | every data section has loading / empty / error states (05-COPY §6); if the API is down, nginx keeps serving its last good copy (§2.1) |

## 8. Testing

| Level | Tool | Scope |
|---|---|---|
| Unit | Vitest | formatters, block renderer, hooks |
| Component | Vitest + Testing Library | every primitive and domain component: data, empty, error, loading states; accessibility queries |
| Visual | Playwright screenshots vs Figma frames | every screen, phone + laptop |
| End-to-end | Playwright against a full local stack | main flows for 4 roles (WORKFLOW Phase 5) |
| Budget | build report check | JS budgets above, fail CI on regression |
| Accessibility | axe in Playwright | every screen, no serious violations |
