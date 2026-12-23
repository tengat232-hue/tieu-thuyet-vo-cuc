-- Daily partitions of stats.read_dedupe (M0-12a, DATA-MODEL section 12).
-- The application role has DML only, so this function creates and drops the
-- partitions with the rights of its owner, the migration role.
create function stats.ensure_read_partitions(today date) returns void
language plpgsql
security definer
set search_path = pg_catalog, pg_temp
as $$
declare
    first_day date;
    expired regclass;
begin
    -- The API at start and the daily job may call this at the same moment.
    perform pg_advisory_xact_lock(hashtextextended('stats.ensure_read_partitions', 0));

    for ahead in 0..2 loop
        first_day := today + ahead;
        execute format(
            'create table if not exists stats.%I partition of stats.read_dedupe for values from (%L) to (%L)',
            'read_dedupe_' || to_char(first_day, 'YYYY_MM_DD'), first_day, first_day + 1
        );
    end loop;

    -- A bound reads: FOR VALUES FROM ('2026-12-18') TO ('2026-12-19')
    for expired in
        select c.oid::regclass
        from pg_inherits i
        join pg_class c on c.oid = i.inhrelid
        where i.inhparent = 'stats.read_dedupe'::regclass
          and substring(pg_get_expr(c.relpartbound, c.oid) from $re$TO \('([^']+)'\)$re$)::date <= today - 2
    loop
        execute format('drop table %s', expired);
    end loop;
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
