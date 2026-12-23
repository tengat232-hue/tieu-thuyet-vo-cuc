-- Job queue safety (M0-05a, DATA-MODEL section 11).
-- One row per schedule: the newest slot that was enqueued.
create table platform.schedule_slots (
    schedule text primary key,
    last_slot bigint not null,
    updated_at timestamptz not null default now()
);

-- Runs whose worker never reported back.
alter table platform.jobs add column lost_runs int not null default 0;
