-- Last enqueued slot of each schedule, and runs whose worker never reported back (M0-05a).
create table platform.schedule_slots (
    schedule text primary key,
    last_slot bigint not null,
    updated_at timestamptz not null default now()
);

alter table platform.jobs add column lost_runs int not null default 0;

do $$
begin
    if exists (select 1 from pg_roles where rolname = 'vocuc_app') then
        execute 'grant select, insert, update, delete on platform.schedule_slots to vocuc_app';
    end if;
end
$$;
