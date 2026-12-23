# Integration checkpoints

Each folder `ic<n>/` is one checkpoint of `docs/INTEGRATION.md` §9. The tests run the real `vocuc` program on a
real PostgreSQL, without mocks. The Playwright tests of the website are in `frontend/e2e/`.

## Run

From the repository root:

```bash
just setup     # once: installs the packages of frontend/
just up        # local PostgreSQL
just e2e-ic    # every suite in e2e/ic*/
```

`just e2e` runs the Playwright tests, and then these suites if `VOCUC_TEST_DATABASE_URL` is set. If it is not
set, the output says that they were skipped.

One suite only, with a server that is already built:

```bash
cd frontend
VOCUC_BIN=/absolute/path/to/vocuc VOCUC_TEST_DATABASE_URL=postgres://… \
  pnpm exec vitest run --config ../e2e/vitest.config.ts ../e2e/ic1/api.test.ts
```

## What it needs

- `psql` on the `PATH`
- Node and pnpm. Vitest comes from `frontend/node_modules`; this folder has no packages of its own.

| Variable | Meaning | Without it, `just e2e-ic` |
|---|---|---|
| `VOCUC_TEST_DATABASE_URL` | PostgreSQL with a role that may create databases | uses the database of `just up` |
| `VOCUC_BIN` | absolute path of the `vocuc` program to test | builds it from `backend/` |

A suite creates a database with a random name and drops it at the end. It never touches the database that the
URL names. After a run that was killed, a `vocuc_ic1_…` database can stay behind; drop it by hand.

## Add a suite

Put `*.test.ts` files in `e2e/ic<n>/`. `vitest.config.ts` finds them, and runs the files one after another.
Tests in any other folder of `e2e/` are not part of these suites and need a Vitest config of their own.
