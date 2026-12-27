-- Reference for the proof of the CN-03 pack. Never merged.
create table discovery.ranking_entries (
    kind text not null check (kind in ('hot', 'weekly', 'monthly', 'all_time', 'new')),
    rank int not null check (rank >= 1),
    story_id uuid not null,
    score double precision not null,
    computed_at timestamptz not null default now(),
    primary key (kind, rank),
    unique (kind, story_id)
);
create table discovery.ranking_baselines (
    kind text not null check (kind in ('hot', 'weekly', 'monthly', 'all_time', 'new')),
    day date not null,
    story_id uuid not null,
    rank int not null check (rank >= 1),
    primary key (kind, day, story_id)
);
