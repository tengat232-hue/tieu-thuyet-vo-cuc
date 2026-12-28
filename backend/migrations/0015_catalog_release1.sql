-- Catalog base for Release 1 (CN-02): the tables, columns and counters
-- that the catalog features of Release 1 are built on.
--
-- The program of v0.1.0 keeps working on this database, also `add-story`:
-- a new column of an old table is nullable or has a constant default, and
-- `author_profiles.name_key` is nullable because SQL cannot compute it.
-- No statement rewrites or checks all of `stories`, `chapters` or
-- `chapter_revisions`.
-- vocuc_readonly gets nothing here (migration 0012); vocuc_app may read
-- and change every table by the default privileges of the migrator.

-- Authors: the comparison key of the pen name, and the follower counter
-- that only `change_author_followers` writes.
alter table catalog.author_profiles
    add column name_key text,
    add column follower_count int not null default 0;
create unique index author_profiles_name_key_idx
    on catalog.author_profiles (name_key);

-- Stories: search text, the review text for the author, and the version
-- behind the Studio ETag.
alter table catalog.stories
    add column title_norm text not null default '',
    add column search_doc tsvector not null default ''::tsvector,
    add column review_reason text,
    add column version bigint not null default 1;

-- Chapters: the version behind the Studio ETag.
alter table catalog.chapters
    add column version bigint not null default 1;

-- The fixed genre tree, seeded by CT-01.
create table catalog.genres (
    id smallint primary key,
    parent_id smallint references catalog.genres (id),
    slug citext not null unique,
    name text not null,
    sort_order int not null default 0
);

create table catalog.tags (
    id bigint generated always as identity primary key,
    slug citext not null unique,
    name text not null,
    story_count int not null default 0
);

create table catalog.story_genres (
    story_id uuid not null references catalog.stories (id),
    genre_id smallint not null references catalog.genres (id),
    primary key (story_id, genre_id)
);
create index story_genres_genre_id_idx on catalog.story_genres (genre_id);

create table catalog.story_tags (
    story_id uuid not null references catalog.stories (id),
    tag_id bigint not null references catalog.tags (id),
    primary key (story_id, tag_id)
);
create index story_tags_tag_id_idx on catalog.story_tags (tag_id);

-- Old slugs of a story, answered with a redirect.
create table catalog.story_slug_history (
    slug citext primary key,
    story_id uuid not null references catalog.stories (id)
);
create index story_slug_history_story_id_idx
    on catalog.story_slug_history (story_id);

-- The milestones of the story thread, at most 50 per story.
create table catalog.story_milestones (
    story_id uuid not null references catalog.stories (id),
    chapter_id uuid not null references catalog.chapters (id),
    title text not null check (char_length(title) <= 60),
    position int not null,
    primary key (story_id, chapter_id)
);

-- The working copy of a chapter in Studio, over its last revision.
create table catalog.chapter_drafts (
    chapter_id uuid primary key references catalog.chapters (id),
    title text not null,
    content jsonb compression lz4 not null,
    version bigint not null default 1,
    base_revision_id uuid references catalog.chapter_revisions (id)
);

-- What search reads, kept beside the story so the story row stays narrow.
create table catalog.story_search (
    story_id uuid primary key references catalog.stories (id),
    doc tsvector not null default ''::tsvector,
    title_norm text not null default '',
    popularity double precision not null default 0,
    last_chapter_at timestamptz
);

-- The denormalized counters of a story (DATA-MODEL section 5). A story
-- without a row here has counted nothing yet. fillfactor leaves room so
-- batched updates stay HOT updates.
create table catalog.story_counters (
    story_id uuid primary key references catalog.stories (id),
    total_reads bigint not null default 0,
    follower_count int not null default 0,
    comment_count int not null default 0,
    rating_count int not null default 0,
    rating_sum bigint not null default 0,
    rating_sq_sum bigint not null default 0,
    hot_l_reads double precision not null default 0,
    hot_l_follows double precision not null default 0,
    hot_l_comments double precision not null default 0,
    hot_l_ratings double precision not null default 0,
    hot_l_chapters double precision not null default 0
) with (fillfactor = 80);
