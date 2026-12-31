-- Community base (CN-03): comments, ratings, follows and first votes.
-- No foreign keys to other modules: a story, chapter or user is named by
-- id only. `user_id` and `story_author_id` become null when the person
-- leaves; the comment stays as a shell for its replies.
-- vocuc_readonly gets nothing here (migration 0012); vocuc_app may read
-- and change every table by the default privileges of the migrator.

create table community.comments (
    id uuid primary key,
    story_id uuid not null,
    chapter_id uuid,
    paragraph_id text,
    parent_id uuid,
    user_id uuid,
    story_author_id uuid,
    body text not null,
    state text not null default 'visible'
        check (state in ('visible', 'hidden', 'deleted')),
    hidden_by text check (hidden_by in ('author', 'staff')),
    is_author_reply boolean not null default false,
    reply_count integer not null default 0 check (reply_count >= 0),
    created_at timestamptz not null default now(),
    edited_at timestamptz
);
create index comments_chapter_idx
    on community.comments (chapter_id, paragraph_id, created_at);
create index comments_story_idx
    on community.comments (story_id, created_at) where chapter_id is null;
create index comments_parent_idx
    on community.comments (parent_id, created_at);
create index comments_user_idx
    on community.comments (user_id, created_at);
create index comments_story_author_idx
    on community.comments (story_author_id, id desc);

-- Visible comments of a chapter; paragraph_id '' is the chapter itself.
create table community.comment_counts (
    chapter_id uuid not null,
    paragraph_id text not null,
    visible integer not null check (visible >= 0),
    primary key (chapter_id, paragraph_id)
);

create table community.ratings (
    story_id uuid not null,
    user_id uuid not null,
    score smallint not null check (score between 1 and 5),
    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),
    primary key (story_id, user_id)
);

create table community.story_follows (
    user_id uuid not null,
    story_id uuid not null,
    created_at timestamptz not null default now(),
    primary key (user_id, story_id)
);
create index story_follows_story_idx
    on community.story_follows (story_id, user_id);

create table community.author_follows (
    user_id uuid not null,
    author_id uuid not null,
    created_at timestamptz not null default now(),
    primary key (user_id, author_id)
);
create index author_follows_author_idx
    on community.author_follows (author_id, user_id);

-- The first vote of a reader on a story, once per kind (CN-03).
create table community.first_votes (
    user_id uuid not null,
    story_id uuid not null,
    kind text not null check (kind in ('follow', 'rating', 'comment')),
    primary key (user_id, story_id, kind)
);
