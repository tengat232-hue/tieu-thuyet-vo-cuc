-- Governance base (CN-01): audit log, settings, feature flags, announcements.
--
-- Rights of vocuc_readonly (#306): from here on it gets nothing by default.
-- What it may read is granted table by table, and never in identity,
-- governance, library or notify. It keeps what it could read before.
do $$
begin
    if exists (select 1 from pg_roles where rolname = 'vocuc_readonly') then
        execute 'alter default privileges for role vocuc_migrator
                 revoke select on tables from vocuc_readonly';
    end if;
end
$$;

create table governance.audit_log (
    id bigint generated always as identity primary key,
    at timestamptz not null,
    actor_id uuid,
    actor_capabilities jsonb not null default '[]'::jsonb,
    action text not null,
    target_type text not null,
    target_id text not null,
    before jsonb,
    after jsonb,
    reason text,
    request_id text,
    ip_prefix text
);
create index audit_log_at_idx on governance.audit_log (at desc);
create index audit_log_actor_idx on governance.audit_log (actor_id, at desc);
create index audit_log_target_idx on governance.audit_log (target_type, target_id);

create table governance.settings (
    key text primary key,
    value jsonb not null,
    updated_by uuid,
    updated_at timestamptz not null default now()
);

create table governance.feature_flags (
    key text primary key,
    enabled boolean not null,
    description text not null default '',
    updated_by uuid,
    updated_at timestamptz not null default now()
);

create table governance.announcements (
    id bigint generated always as identity primary key,
    text text not null check (char_length(text) <= 200),
    link text,
    starts_at timestamptz not null,
    ends_at timestamptz not null,
    created_by uuid,
    created_at timestamptz not null default now()
);

-- Append-only (DATA-MODEL section 12): the application inserts and selects.
do $$
begin
    if exists (select 1 from pg_roles where rolname = 'vocuc_app') then
        execute 'revoke update, delete on governance.audit_log from vocuc_app';
    end if;
end
$$;

insert into governance.settings (key, value) values
    ('moderation.prereview', '"untrusted"'),
    ('ranking.prefix_full_weight', '10'),
    ('limits.story_title_max', '120'),
    ('limits.synopsis_max', '3000'),
    ('limits.synopsis_min_submit', '50'),
    ('limits.chapter_title_max', '150'),
    ('limits.chapter_words_max', '50000'),
    ('limits.chapter_words_warn', '300'),
    ('limits.cover_bytes_max', '5242880'),
    ('limits.comment_chars_max', '2000'),
    ('limits.new_account_comments_per_hour', '5'),
    ('limits.upload_image_bytes_max', '5242880'),
    ('limits.upload_doc_bytes_max', '20971520'),
    ('limits.upload_day_bytes_max', '104857600'),
    ('limits.upload_total_bytes_max', '209715200'),
    ('limits.scheduled_days_max', '90'),
    ('limits.soft_delete_days', '30')
on conflict (key) do nothing;

insert into governance.feature_flags (key, enabled, description) values
    ('registration', true, 'Cho phép đăng ký tài khoản mới'),
    ('comments', true, 'Cho phép bình luận'),
    ('uploads', true, 'Cho phép tải ảnh lên'),
    ('captcha', true, 'Yêu cầu captcha ở các biểu mẫu')
on conflict (key) do nothing;
