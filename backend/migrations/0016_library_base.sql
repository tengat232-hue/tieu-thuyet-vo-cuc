-- Reference for the proof of the CN-02 pack. Never merged.
create table library.library_entries (
    user_id uuid not null, story_id uuid not null, in_reading boolean not null default false,
    is_favorite boolean not null default false, added_at timestamptz not null default now(),
    last_read_at timestamptz, primary key (user_id, story_id)
);
create table library.reading_progress (
    user_id uuid not null, story_id uuid not null, chapter_number int not null,
    paragraph_id text, updated_at timestamptz not null default now(), primary key (user_id, story_id)
);
create table library.story_reads (
    user_id uuid not null, story_id uuid not null, read_bitmap bytea not null,
    primary key (user_id, story_id)
);
create table library.bookmarks (
    id uuid primary key, user_id uuid not null, chapter_id uuid not null, paragraph_id text,
    note text, created_at timestamptz not null default now()
);
