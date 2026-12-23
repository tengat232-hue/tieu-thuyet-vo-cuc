create function stats.ensure_read_partitions(today date) returns void
language plpgsql security definer set search_path = pg_catalog, pg_temp as $$
declare d date; r record;
begin
    perform pg_advisory_xact_lock(hashtextextended('stats.ensure_read_partitions', 0));
    for d in select today + n from generate_series(0, 2) n loop
        execute format('create table if not exists stats.%I partition of stats.read_dedupe for values from (%L) to (%L)',
            'read_dedupe_' || to_char(d, 'YYYY_MM_DD'), d, d + 1);
    end loop;
    for r in select c.relname, substring(pg_get_expr(c.relpartbound, c.oid) from $re$TO \('([0-9-]+)'$re$)::date as upper
             from pg_inherits i join pg_class c on c.oid = i.inhrelid
             where i.inhparent = 'stats.read_dedupe'::regclass loop
        if r.upper <= today - 2 then execute format('drop table stats.%I', r.relname); end if;
    end loop;
end $$;
revoke execute on function stats.ensure_read_partitions(date) from public;
do $$ begin
    if exists (select from pg_roles where rolname = 'vocuc_app') then
        grant execute on function stats.ensure_read_partitions(date) to vocuc_app;
    end if;
end $$;
