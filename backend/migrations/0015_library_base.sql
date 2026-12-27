-- Library base (Release 0.9 step 3, issue #365; LB-01 names and shapes):
-- bookshelf flags, reading progress, read chapters (history) and bookmarks,
-- all per user. vocuc_readonly gets nothing here (migration 0012 took away
-- its default right on new tables, and library is named there).

-- ID-02: consent time and version of the terms are stored at registration.
alter table identity.users
    add column consent_at timestamptz,
    add column consent_version text;

create table library.entries (
    user_id uuid not null references identity.users (id),
    story_id uuid not null references catalog.stories (id),
    in_reading boolean not null default false,
    is_favorite boolean not null default false,
    following boolean not null default false,
    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),
    primary key (user_id, story_id)
);
create index entries_user_updated_idx on library.entries (user_id, updated_at desc);

create table library.progress (
    user_id uuid not null references identity.users (id),
    story_id uuid not null references catalog.stories (id),
    chapter_number int not null check (chapter_number between 1 and 100000),
    paragraph_id text,
    updated_at timestamptz not null default now(),
    primary key (user_id, story_id)
);
create index progress_user_updated_idx on library.progress (user_id, updated_at desc);

create table library.read_chapters (
    user_id uuid not null references identity.users (id),
    story_id uuid not null references catalog.stories (id),
    chapter_number int not null check (chapter_number between 1 and 100000),
    read_at timestamptz not null default now(),
    primary key (user_id, story_id, chapter_number)
);

create table library.bookmarks (
    id uuid primary key,
    user_id uuid not null references identity.users (id),
    story_id uuid not null references catalog.stories (id),
    chapter_id uuid not null references catalog.chapters (id),
    chapter_number int not null check (chapter_number between 1 and 100000),
    paragraph_id text not null default '',
    note text not null default '',
    created_at timestamptz not null default now(),
    unique (user_id, chapter_id, paragraph_id)
);
create index bookmarks_user_created_idx on library.bookmarks (user_id, created_at desc);
