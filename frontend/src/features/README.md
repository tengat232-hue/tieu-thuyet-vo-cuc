# Features

One folder per feature: `src/features/<name>/` holds its components, hooks,
`texts.ts` (its Vietnamese texts; there is no shared dictionary to edit) and
its tests.

Borders (RELEASE-1 §3, checked by the ESLint rule `vocuc/feature-borders`):

- A feature may import `components/ui`, `components/layout` and `lib`.
- A feature never imports another feature. Common things live in
  `components/` or `lib/` and have one owner.
- Only `src/app` may import a feature. A page is thin: it loads data and
  renders one feature.
- Heavy libraries (TanStack Query, React Hook Form, Tiptap, charts) appear
  only in the `studio`, `kiem-duyet`, `quan-tri` and `(account)` areas;
  `check-budget` fails otherwise.

Tests answer the API with `fakeApi` from `src/test/api.ts`; an answer that
does not fit the OpenAPI types does not compile.
