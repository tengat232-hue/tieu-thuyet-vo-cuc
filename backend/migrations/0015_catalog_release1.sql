-- Reference for the proof of the CN-02 pack. Never merged.
alter table catalog.author_profiles
    add column name_key text unique,
    add column follower_count int not null default 0;
create table catalog.story_counters (
    story_id uuid primary key references catalog.stories (id),
    total_reads bigint not null default 0,
    follower_count int not null default 0,
    comment_count int not null default 0,
    rating_count int not null default 0,
    rating_sum bigint not null default 0,
    rating_sq_sum bigint not null default 0,
    hot_l_reads float8 not null default 0,
    hot_l_follows float8 not null default 0,
    hot_l_comments float8 not null default 0,
    hot_l_ratings float8 not null default 0,
    hot_l_chapters float8 not null default 0
) with (fillfactor = 80);
create table catalog.genres (
    id smallint primary key, parent_id smallint references catalog.genres (id),
    slug text not null unique, name text not null, sort_order int not null default 0
);
create table catalog.tags (
    id bigint generated always as identity primary key,
    slug citext not null unique, name text not null, story_count int not null default 0
);
create table catalog.story_genres (
    story_id uuid not null references catalog.stories (id),
    genre_id smallint not null references catalog.genres (id), primary key (story_id, genre_id)
);
create table catalog.story_tags (
    story_id uuid not null references catalog.stories (id),
    tag_id bigint not null references catalog.tags (id), primary key (story_id, tag_id)
);
create table catalog.story_slug_history (
    slug citext primary key, story_id uuid not null references catalog.stories (id)
);
create table catalog.story_milestones (
    story_id uuid not null references catalog.stories (id),
    chapter_id uuid not null references catalog.chapters (id),
    title text not null, position int not null, primary key (story_id, chapter_id)
);
create table catalog.chapter_drafts (
    chapter_id uuid primary key references catalog.chapters (id),
    title text not null default '', content jsonb not null,
    version int not null default 1, base_revision_id uuid
);
create table catalog.story_search (
    story_id uuid primary key references catalog.stories (id),
    doc tsvector not null, title_norm text not null,
    popularity float8 not null default 0, last_chapter_at timestamptz
);
-- PLANT: goes through the whole table under the lock; the second line only keeps other tests quiet.
alter table catalog.chapters alter column current_revision_id set not null;
alter table catalog.chapters alter column current_revision_id drop not null;
