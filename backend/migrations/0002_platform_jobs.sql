create table platform.jobs (
    id bigint generated always as identity primary key,
    kind text not null,
    payload jsonb not null,
    dedupe_key text,
    run_at timestamptz not null default now(),
    attempts smallint not null default 0,
    max_attempts smallint not null default 8,
    locked_by text,
    locked_until timestamptz,
    last_error text,
    created_at timestamptz not null default now(),
    finished_at timestamptz,
    dead_at timestamptz
);

create index jobs_run_at_pending_idx
    on platform.jobs (run_at)
    where finished_at is null;

create unique index jobs_dedupe_key_pending_idx
    on platform.jobs (dedupe_key)
    where finished_at is null;
