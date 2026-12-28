-- Alerts and nightly checks (OP-02): the state of each alert, so a restart
-- does not repeat messages; the counted requests of each minute; the first
-- disk value of each day for the forecast; the minute a round belongs to.
create table platform.alert_state (
    kind text primary key,
    firing boolean not null default false,
    announced boolean not null default false,
    suppressed bigint not null default 0,
    last_sent_at timestamptz
);

create table platform.request_counts (
    minute timestamptz primary key,
    requests bigint not null default 0,
    errors bigint not null default 0
);

create table platform.disk_days (
    day date primary key,
    used bigint not null
);

create table platform.alert_rounds (
    minute timestamptz primary key
);
