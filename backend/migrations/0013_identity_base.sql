-- Identity base (CN-01): accounts, sessions, roles and capabilities.
-- vocuc_readonly gets nothing here: migration 0012 took away its default
-- right on new tables (#306).

create extension if not exists citext;

create table identity.users (
    id uuid primary key,
    handle citext not null unique,
    email citext unique,
    email_verified_at timestamptz,
    display_name text not null,
    avatar_media_id uuid,
    bio text not null default '',
    status text not null default 'unverified'
        check (status in ('unverified', 'active', 'suspended', 'banned', 'deleted')),
    suspended_until timestamptz,
    totp_secret_enc bytea,
    totp_enabled_at timestamptz,
    is_owner boolean not null default false,
    password_version int not null default 1,
    mfa_failures int not null default 0,
    mfa_key_id text,
    mfa_locked_at timestamptz,
    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),
    deleted_at timestamptz
);
create unique index users_one_owner_idx on identity.users (is_owner) where is_owner;

create table identity.credentials (
    user_id uuid primary key references identity.users (id),
    password_hash text not null,
    password_changed_at timestamptz not null default now()
);

create table identity.sessions (
    id uuid primary key,
    user_id uuid not null references identity.users (id),
    token_hash bytea not null unique,
    created_at timestamptz not null default now(),
    last_seen_at timestamptz not null default now(),
    idle_expires_at timestamptz not null,
    absolute_expires_at timestamptz not null,
    ip_prefix text,
    user_agent text,
    mfa_at timestamptz
);
create index sessions_user_idx on identity.sessions (user_id);

create table identity.email_tokens (
    token_hash bytea primary key,
    user_id uuid not null references identity.users (id),
    purpose text not null check (purpose in ('verify_email', 'reset_password')),
    expires_at timestamptz not null,
    used_at timestamptz
);
create index email_tokens_user_idx on identity.email_tokens (user_id);

create table identity.roles (
    id smallint primary key,
    key citext not null unique,
    name text not null,
    is_system boolean not null default true
);

create table identity.role_capabilities (
    role_id smallint not null references identity.roles (id),
    capability text not null,
    primary key (role_id, capability)
);

create table identity.user_roles (
    user_id uuid not null references identity.users (id),
    role_id smallint not null references identity.roles (id),
    granted_by uuid,
    granted_at timestamptz not null default now(),
    primary key (user_id, role_id)
);

create table identity.security_events (
    id bigint generated always as identity primary key,
    at timestamptz not null default now(),
    user_id uuid,
    kind text not null check (kind in (
        'password_changed', 'mfa_enabled', 'mfa_disabled', 'mfa_locked',
        'mfa_reset', 'staff_login_new_device', 'admin_added')),
    request_id text
);
create index security_events_at_idx on identity.security_events (at desc);

-- Append-only, like the audit log. The daily job of ID-01 deletes rows older
-- than 90 days through this function, owned by the migrator.
do $$
begin
    if exists (select 1 from pg_roles where rolname = 'vocuc_app') then
        execute 'revoke update, delete on identity.security_events from vocuc_app';
    end if;
end
$$;

create function identity.delete_old_security_events() returns bigint
language sql security definer set search_path = identity, pg_temp
as $$
    with gone as (
        delete from identity.security_events
        where at < now() - interval '90 days'
        returning 1
    )
    select count(*) from gone
$$;

do $$
begin
    if exists (select 1 from pg_roles where rolname = 'vocuc_app') then
        execute 'grant execute on function identity.delete_old_security_events() to vocuc_app';
    end if;
end
$$;

-- Seeded roles and capabilities: DOMAIN section 4, exactly.
insert into identity.roles (id, key, name, is_system) values
    (1, 'reader', 'Độc giả', true),
    (2, 'author', 'Tác giả', true),
    (3, 'staff', 'Nhân viên', true),
    (4, 'admin', 'Quản trị viên', true),
    (5, 'staff-moderation', 'Kiểm duyệt', false),
    (6, 'staff-support', 'Hỗ trợ', false)
on conflict (id) do nothing;

insert into identity.role_capabilities (role_id, capability)
select r.id, c.capability
from identity.roles r
join (values
    ('reader', 'library.manage'), ('reader', 'comment.create'),
    ('reader', 'rating.create'), ('reader', 'report.create'),
    ('reader', 'author.profile.create'),
    ('author', 'library.manage'), ('author', 'comment.create'),
    ('author', 'rating.create'), ('author', 'report.create'),
    ('author', 'author.profile.create'), ('author', 'story.create'),
    ('author', 'story.manage.own'), ('author', 'chapter.manage.own'),
    ('author', 'media.upload'), ('author', 'comment.hide.own_story'),
    ('author', 'comment.reply.as_author'),
    ('staff-moderation', 'library.manage'), ('staff-moderation', 'comment.create'),
    ('staff-moderation', 'rating.create'), ('staff-moderation', 'report.create'),
    ('staff-moderation', 'author.profile.create'),
    ('staff-moderation', 'moderation.queue.view'), ('staff-moderation', 'story.review'),
    ('staff-moderation', 'chapter.review'), ('staff-moderation', 'story.hide.any'),
    ('staff-moderation', 'chapter.hide.any'), ('staff-moderation', 'comment.hide.any'),
    ('staff-moderation', 'user.view'), ('staff-moderation', 'user.suspend'),
    ('staff-support', 'library.manage'), ('staff-support', 'comment.create'),
    ('staff-support', 'rating.create'), ('staff-support', 'report.create'),
    ('staff-support', 'author.profile.create'),
    ('staff-support', 'user.view'), ('staff-support', 'user.suspend'),
    ('admin', 'library.manage'), ('admin', 'comment.create'),
    ('admin', 'rating.create'), ('admin', 'report.create'),
    ('admin', 'author.profile.create'), ('admin', 'story.create'),
    ('admin', 'story.manage.own'), ('admin', 'chapter.manage.own'),
    ('admin', 'media.upload'), ('admin', 'comment.hide.own_story'),
    ('admin', 'comment.reply.as_author'), ('admin', 'moderation.queue.view'),
    ('admin', 'story.review'), ('admin', 'chapter.review'),
    ('admin', 'story.hide.any'), ('admin', 'chapter.hide.any'),
    ('admin', 'comment.hide.any'), ('admin', 'user.view'),
    ('admin', 'user.suspend'), ('admin', 'content.takedown'),
    ('admin', 'user.ban'), ('admin', 'user.roles.assign'),
    ('admin', 'role.manage'), ('admin', 'settings.manage'),
    ('admin', 'flags.manage'), ('admin', 'ranking.manage'),
    ('admin', 'announcement.manage'), ('admin', 'audit.view'),
    ('admin', 'admin.dashboard.view')
) as c (role_key, capability) on c.role_key = r.key::text
on conflict do nothing;
