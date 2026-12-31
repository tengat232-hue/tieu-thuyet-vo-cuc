-- Statistics base for Release 1 (CN-03): trusted reads, the prefix reads
-- and day keys behind them, samples and unusual traffic.
-- The program before this module goes on counting: the new column of
-- `story_stats_daily` has a constant default.

alter table stats.story_stats_daily
    add column trusted_reads float8 not null default 0;

-- One row per (day, story, 8-byte reader prefix), partitioned by day
-- like `read_dedupe`; `ensure_read_partitions` below cares for both.
create table stats.prefix_reads (
    day date not null,
    story_id uuid not null,
    prefix bytea not null check (octet_length(prefix) = 8),
    reads integer not null,
    primary key (day, story_id, prefix)
) partition by range (day);

create table stats.day_keys (
    day date primary key,
    key bytea not null
);

create table stats.metrics_samples (
    key text not null,
    at timestamptz not null,
    value float8 not null,
    primary key (key, at)
);

create table stats.unusual_traffic (
    story_id uuid not null,
    day date not null,
    test text not null check (test in ('burst', 'diversity', 'jump')),
    reads integer not null,
    ratio float8,
    created_at timestamptz not null default now(),
    primary key (story_id, day)
);

-- Partitions (M0-12a rules, CN-03): `read_dedupe` today and 2 more days,
-- `prefix_reads` today and 3 more; in both, and in `day_keys`, a day
-- older than today - 2 goes. The application role has DML only, so this
-- function does the work with the rights of its owner, the migrator.
create or replace function stats.ensure_read_partitions(today date) returns void
language plpgsql
security definer
set search_path = pg_catalog, pg_temp
as $$
declare
    spec record;
    first_day date;
    expired regclass;
begin
    -- The API at start and the daily job may call this at the same moment.
    perform pg_advisory_xact_lock(hashtextextended('stats.ensure_read_partitions', 0));

    for spec in
        select * from (values ('read_dedupe', 2), ('prefix_reads', 3)) as t(name, ahead)
    loop
        for ahead in 0..spec.ahead loop
            first_day := today + ahead;
            execute format(
                'create table if not exists stats.%I partition of stats.%I '
                'for values from (%L) to (%L)',
                spec.name || '_' || to_char(first_day, 'YYYY_MM_DD'),
                spec.name, first_day, first_day + 1
            );
        end loop;

        -- A bound reads: FOR VALUES FROM ('2026-12-18') TO ('2026-12-19')
        for expired in
            select c.oid::regclass
            from pg_inherits i
            join pg_class c on c.oid = i.inhrelid
            where i.inhparent = ('stats.' || spec.name)::regclass
              and substring(pg_get_expr(c.relpartbound, c.oid)
                            from $re$TO \('([^']+)'\)$re$)::date <= today - 2
        loop
            execute format('drop table %s', expired);
        end loop;
    end loop;

    delete from stats.day_keys where day < today - 2;
end
$$;

-- The function drops tables: only the application role may call it.
revoke execute on function stats.ensure_read_partitions(date) from public;
do $$
begin
    if exists (select 1 from pg_roles where rolname = 'vocuc_app') then
        execute 'grant execute on function stats.ensure_read_partitions(date) to vocuc_app';
    end if;
end
$$;
