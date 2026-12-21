-- Throwaway M0-26 catalog core migration for verify/m0-26-check (DO NOT MERGE).
create extension if not exists citext;

create type catalog.review_state as enum (
    'draft',
    'pending_review',
    'approved',
    'rejected',
    'hidden',
    'deleted'
);

create type catalog.story_progress as enum (
    'ongoing',
    'completed',
    'hiatus'
);

create type catalog.story_format as enum (
    'novel',
    'manga',
    'comic',
    'webtoon'
);

create type catalog.reading_direction as enum (
    'rtl',
    'ltr',
    'vertical'
);

create type catalog.chapter_state as enum (
    'draft',
    'scheduled',
    'published',
    'hidden',
    'deleted'
);

create table catalog.author_profiles (
    user_id uuid primary key,
    pen_name citext not null unique,
    bio text not null default '',
    trusted_at timestamptz,
    created_at timestamptz not null default now()
);

create table catalog.stories (
    id uuid primary key,
    slug citext not null unique,
    author_id uuid not null references catalog.author_profiles (user_id),
    title text not null,
    synopsis text not null default '',
    cover_media_id uuid,
    review_state catalog.review_state not null default 'draft',
    progress catalog.story_progress not null default 'ongoing',
    format catalog.story_format not null default 'novel',
    reading_direction catalog.reading_direction,
    published_chapter_count int not null default 0 check (published_chapter_count >= 0),
    word_count bigint not null default 0 check (word_count >= 0),
    first_published_at timestamptz,
    last_chapter_at timestamptz,
    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),
    deleted_at timestamptz
);

create index stories_visible_last_chapter_idx
    on catalog.stories (last_chapter_at desc)
    where review_state = 'approved' and published_chapter_count > 0 and deleted_at is null;

create index stories_author_idx
    on catalog.stories (author_id);

create table catalog.chapters (
    id uuid primary key,
    story_id uuid not null references catalog.stories (id),
    number int check (number is null or number > 0),
    draft_order int not null default 0,
    title text not null,
    state catalog.chapter_state not null default 'draft',
    scheduled_at timestamptz,
    published_at timestamptz,
    current_revision_id uuid,
    word_count int not null default 0 check (word_count >= 0),
    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),
    unique (story_id, number)
);

create index chapters_toc_idx
    on catalog.chapters (story_id, number)
    include (title, published_at, word_count)
    where state = 'published';

create index chapters_scheduled_idx
    on catalog.chapters (scheduled_at)
    where state = 'scheduled';

create table catalog.chapter_revisions (
    id uuid primary key,
    chapter_id uuid not null references catalog.chapters (id),
    revision_no int not null check (revision_no > 0),
    content jsonb compression lz4 not null,
    author_note text,
    word_count int not null default 0 check (word_count >= 0),
    created_by uuid not null,
    created_at timestamptz not null default now(),
    unique (chapter_id, revision_no)
);
