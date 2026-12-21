create table stats.read_dedupe (
    day date not null,
    viewer_key bytea not null,
    chapter_id uuid not null,
    primary key (day, viewer_key, chapter_id)
) partition by range (day);

create table stats.chapter_stats_daily (
    chapter_id uuid not null,
    day date not null,
    reads int not null default 0,
    rereads int not null default 0,
    primary key (chapter_id, day)
);

create table stats.story_stats_daily (
    story_id uuid not null,
    day date not null,
    reads int not null default 0,
    new_follows int not null default 0,
    new_comments int not null default 0,
    new_ratings int not null default 0,
    primary key (story_id, day)
);
