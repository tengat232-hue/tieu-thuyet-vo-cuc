-- Library base (CN-02): shelf, progress, read marks and bookmarks.
--
-- No foreign keys to other modules' tables: a story or a user is named
-- by id only, and a deleted user's rows are removed by the handler for
-- the identity deletion event.
-- vocuc_readonly gets nothing here (migration 0012, personal data);
-- vocuc_app may read and change every table by the default privileges
-- of the migrator.

-- `last_read_at` is kept in step with the progress row in the same
-- statement, so the shelf needs one index.
create table library.library_entries (
    user_id uuid not null,
    story_id uuid not null,
    in_reading bool not null default false,
    is_favorite bool not null default false,
    added_at timestamptz not null default now(),
    last_read_at timestamptz,
    primary key (user_id, story_id)
);
create index library_entries_shelf_idx
    on library.library_entries (user_id, last_read_at desc);

create table library.reading_progress (
    user_id uuid not null,
    story_id uuid not null,
    chapter_number int not null,
    paragraph_id text,
    updated_at timestamptz not null default now(),
    primary key (user_id, story_id)
);
create index reading_progress_history_idx
    on library.reading_progress (user_id, updated_at desc);

-- Bit n of the bitmap says chapter n was read.
create table library.story_reads (
    user_id uuid not null,
    story_id uuid not null,
    read_bitmap bytea not null default '\x',
    primary key (user_id, story_id)
);

create table library.bookmarks (
    id uuid primary key,
    user_id uuid not null,
    chapter_id uuid not null,
    paragraph_id text,
    note text check (char_length(note) <= 200),
    created_at timestamptz not null default now()
);
create index bookmarks_user_created_idx
    on library.bookmarks (user_id, created_at desc);
