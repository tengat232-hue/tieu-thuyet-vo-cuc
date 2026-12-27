-- Community (Release 0.9 step 5, issue #367; CM-01/CM-02 names and shapes):
-- plain-text comments on a story or one chapter, one reply level, and one
-- 1-5 rating per reader and story. vocuc_readonly gets nothing here
-- (migration 0012 took away its default right on new tables).

create table community.comments (
    id uuid primary key,
    story_id uuid not null references catalog.stories (id),
    chapter_id uuid references catalog.chapters (id),
    user_id uuid not null references identity.users (id),
    parent_id uuid references community.comments (id),
    body text not null check (char_length(body) between 1 and 2000),
    hidden boolean not null default false,
    created_at timestamptz not null default now()
);
create index comments_story_idx on community.comments (story_id, chapter_id, created_at desc);
create index comments_parent_idx on community.comments (parent_id, created_at);

create table community.ratings (
    user_id uuid not null references identity.users (id),
    story_id uuid not null references catalog.stories (id),
    score smallint not null check (score between 1 and 5),
    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),
    primary key (user_id, story_id)
);
create index ratings_story_idx on community.ratings (story_id);
