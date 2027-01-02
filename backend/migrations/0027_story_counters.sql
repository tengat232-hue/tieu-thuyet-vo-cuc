-- Ratings, follows and counters (CM-02).

-- An empty hot sum is -Infinity; 0 would be one event of weight 1.
alter table catalog.story_counters
    alter column hot_l_reads set default '-Infinity',
    alter column hot_l_follows set default '-Infinity',
    alter column hot_l_comments set default '-Infinity',
    alter column hot_l_ratings set default '-Infinity',
    alter column hot_l_chapters set default '-Infinity';

-- The ratings of one reader on one day.
create index ratings_user_idx on community.ratings (user_id, created_at);

-- The plain sums of all handled community events. They may be negative
-- while an event is on its way.
create table stats.vote_sums (
    target_type text not null check (target_type in ('story', 'author')),
    target_id uuid not null,
    followers bigint not null default 0,
    comments bigint not null default 0,
    rating_count bigint not null default 0,
    rating_sum bigint not null default 0,
    rating_sq_sum bigint not null default 0,
    primary key (target_type, target_id)
);
