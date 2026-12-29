-- Discovery base (CN-03): the ranking entries of today and the baselines
-- their movement is measured against (ALGORITHMS-R1 section 10).

create table discovery.ranking_entries (
    kind text not null check (kind in ('hot', 'weekly', 'monthly', 'all_time', 'new')),
    rank integer not null check (rank > 0),
    story_id uuid not null,
    score float8 not null,
    computed_at timestamptz not null default now(),
    primary key (kind, rank),
    unique (kind, story_id)
);

create table discovery.ranking_baselines (
    kind text not null check (kind in ('hot', 'weekly', 'monthly', 'all_time', 'new')),
    day date not null,
    story_id uuid not null,
    rank integer not null check (rank > 0),
    primary key (kind, day, story_id)
);
