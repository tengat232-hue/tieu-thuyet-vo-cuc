-- Reference for the proof of the CN-03 pack. Never merged.
create table notify.notifications (
    id uuid primary key,
    user_id uuid not null,
    kind text not null check (kind in ('new_chapters', 'decision', 'system')),
    payload jsonb not null,
    group_key text not null,
    read_at timestamptz,
    created_at timestamptz not null default now()
);
create index notifications_user_idx on notify.notifications (user_id, created_at desc);
create unique index notifications_unread_idx on notify.notifications (user_id, group_key)
    where read_at is null;
