-- Reference for the proof of the CT-01 pack. Never merged.
alter table catalog.stories
    add column order_reads bigint not null default 0,
    add column order_rating float8 not null default 0;
create index stories_by_updated_idx on catalog.stories (last_chapter_at desc, id desc)
    where review_state = 'approved' and published_chapter_count > 0 and deleted_at is null;
create index stories_by_new_idx on catalog.stories (first_published_at desc, id desc)
    where review_state = 'approved' and published_chapter_count > 0 and deleted_at is null;
create index stories_by_reads_idx on catalog.stories (order_reads desc, id desc)
    where review_state = 'approved' and published_chapter_count > 0 and deleted_at is null;
create index stories_by_rating_idx on catalog.stories (order_rating desc, id desc)
    where review_state = 'approved' and published_chapter_count > 0 and deleted_at is null;
create index if not exists story_genres_genre_id_idx on catalog.story_genres (genre_id, story_id);
create index if not exists story_tags_tag_id_idx on catalog.story_tags (tag_id, story_id);
