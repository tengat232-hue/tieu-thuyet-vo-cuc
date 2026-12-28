-- Media base (CN-01): pictures, who uses them, blocked content.
-- vocuc_readonly gets nothing here (#306, migration 0012).

create table media.media (
    id uuid primary key,
    owner_id uuid not null,
    purpose text not null
        check (purpose in ('cover', 'avatar', 'banner', 'illustration', 'page', 'strip', 'import')),
    state text not null default 'uploading'
        check (state in ('uploading', 'uploaded', 'processing', 'ready', 'failed')),
    sha256 bytea not null,
    original_key text,
    variants jsonb not null default '{}'::jsonb,
    bytes bigint,
    width int,
    height int,
    dominant_rgb bytea,
    dhash bigint,
    failure text,
    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now()
);
create index media_owner_idx on media.media (owner_id);
create index media_sha256_idx on media.media (sha256);

create table media.media_refs (
    media_id uuid not null references media.media (id),
    owner_kind text not null,
    owner_id uuid not null,
    primary key (media_id, owner_kind, owner_id)
);
create index media_refs_owner_idx on media.media_refs (owner_kind, owner_id);

create table media.blocked_hashes (
    sha256 bytea primary key,
    blocked_by uuid,
    blocked_at timestamptz not null default now()
);
