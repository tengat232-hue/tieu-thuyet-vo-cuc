-- Reference for the proof of the CN-03 pack. Never merged.
alter table stats.story_stats_daily
    add column trusted_reads double precision not null default 0;

update stats.story_stats_daily set reads = reads + 1 where day = '2026-12-05';

create table stats.prefix_reads (
    day date not null,
    story_id uuid not null,
    prefix bytea not null check (octet_length(prefix) = 8),
    reads int not null,
    primary key (day, story_id, prefix)
) partition by range (day);
create table stats.day_keys (
    day date primary key,
    key bytea not null
);
create table stats.metrics_samples (
    key text not null,
    at timestamptz not null,
    value double precision not null,
    primary key (key, at)
);
create table stats.unusual_traffic (
    story_id uuid not null,
    day date not null,
    test text not null check (test in ('burst', 'diversity', 'jump')),
    reads int not null,
    ratio double precision,
    created_at timestamptz not null default now(),
    primary key (story_id, day)
);

create or replace function stats.ensure_read_partitions(today date) returns void
language plpgsql
security definer
set search_path = pg_catalog, pg_temp
as $$
declare
    parent text;
    days int;
    first_day date;
    expired regclass;
begin
    -- The API at start and the daily job may call this at the same moment.
    perform pg_advisory_xact_lock(hashtextextended('stats.ensure_read_partitions', 0));

    for parent, days in values ('read_dedupe', 2), ('prefix_reads', 3) loop
        for ahead in 0..days loop
            first_day := today + ahead;
            execute format(
                'create table if not exists stats.%I partition of stats.%I for values from (%L) to (%L)',
                parent || '_' || to_char(first_day, 'YYYY_MM_DD'), parent, first_day, first_day + 1
            );
        end loop;
        for expired in
            select c.oid::regclass
            from pg_inherits i
            join pg_class c on c.oid = i.inhrelid
            where i.inhparent = ('stats.' || parent)::regclass
              and substring(pg_get_expr(c.relpartbound, c.oid) from $re$TO \('([^']+)'\)$re$)::date <= today - 2
        loop
            execute format('drop table %s', expired);
        end loop;
    end loop;
    delete from stats.day_keys where day < today - 2;
end
$$;
