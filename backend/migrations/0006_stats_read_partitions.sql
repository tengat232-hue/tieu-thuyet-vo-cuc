-- Rotates the partitions of stats.read_dedupe with the rights of the owner (M0-12a):
-- the application role may only read and write rows.
create function stats.ensure_read_partitions(today date) returns void
language plpgsql
security definer
set search_path = pg_catalog, pg_temp
as $$
declare
    first_day date;
    part record;
begin
    -- The API at start and the daily job may run at the same moment.
    perform pg_advisory_xact_lock(hashtext('stats.ensure_read_partitions'));
    for part in
        select c.relname as name,
               substring(pg_get_expr(c.relpartbound, c.oid) from 'TO \(''([0-9-]+)''')::date as ends
        from pg_inherits i
        join pg_class c on c.oid = i.inhrelid
        where i.inhparent = 'stats.read_dedupe'::regclass
    loop
        if part.ends <= today - 2 then
            execute format('drop table stats.%I', part.name);
        end if;
    end loop;
    for n in 0..2 loop
        first_day := today + n;
        execute format(
            'create table if not exists stats.%I partition of stats.read_dedupe for values from (%L) to (%L)',
            'read_dedupe_' || to_char(first_day, 'YYYY_MM_DD'), first_day, first_day + 1
        );
    end loop;
end
$$;

revoke all on function stats.ensure_read_partitions(date) from public;

do $$
begin
    if exists (select 1 from pg_roles where rolname = 'vocuc_app') then
        execute 'grant execute on function stats.ensure_read_partitions(date) to vocuc_app';
    end if;
end
$$;
