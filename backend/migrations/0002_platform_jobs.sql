-- Durable job queue / outbox (M0-05, ADR-009, DATA-MODEL section 11).
create table platform.jobs (
    id bigint generated always as identity primary key,
    kind text not null,
    payload jsonb not null default '{}'::jsonb,
    dedupe_key text,
    run_at timestamptz not null default now(),
    attempts int not null default 0,
    max_attempts int not null default 8,
    locked_by text,
    locked_until timestamptz,
    last_error text,
    created_at timestamptz not null default now(),
    finished_at timestamptz,
    dead_at timestamptz
);

create index jobs_pending_idx on platform.jobs (run_at) where finished_at is null;
create unique index jobs_dedupe_idx on platform.jobs (dedupe_key) where finished_at is null;
