-- OP-02: what the alerts remember across a restart, and the counted requests.
create table platform.alert_state (
    kind text primary key,
    told boolean not null default false,
    last_alarm_at timestamptz,
    suppressed bigint not null default 0
);

-- One row: the last UTC minute that was checked, and the forecast of the disk.
create table platform.alert_checks (
    id boolean primary key default true check (id),
    last_minute bigint not null,
    disk_day bigint not null default -1,
    disk_values bigint not null default 0,
    disk_level double precision not null default 0,
    disk_trend double precision not null default 0
);

create table platform.request_counts (
    minute bigint primary key,
    requests bigint not null,
    errors bigint not null
);
