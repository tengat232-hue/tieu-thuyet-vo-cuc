-- CT-01: columns and partial indexes for the four public list orders.
alter table catalog.stories
    add column list_reads bigint not null default 0,
    add column list_rating double precision not null default 0;
create index stories_list_updated_idx on catalog.stories (last_chapter_at desc nulls last, id desc)
    where review_state = 'approved' and published_chapter_count > 0 and deleted_at is null;
create index stories_list_new_idx on catalog.stories (first_published_at desc nulls last, id desc)
    where review_state = 'approved' and published_chapter_count > 0 and deleted_at is null;
create index stories_list_reads_idx on catalog.stories (list_reads desc, id desc)
    where review_state = 'approved' and published_chapter_count > 0 and deleted_at is null;
create index stories_list_rating_idx on catalog.stories (list_rating desc, id desc)
    where review_state = 'approved' and published_chapter_count > 0 and deleted_at is null;
create index story_genres_genre_story_idx on catalog.story_genres (genre_id, story_id);
create index story_tags_tag_story_idx on catalog.story_tags (tag_id, story_id);
create index stories_list_filter_updated_idx on catalog.stories
    (progress, published_chapter_count, last_chapter_at desc nulls last, id desc)
    where review_state = 'approved' and published_chapter_count > 0 and deleted_at is null;
create index stories_list_filter_new_idx on catalog.stories
    (progress, published_chapter_count, first_published_at desc nulls last, id desc)
    where review_state = 'approved' and published_chapter_count > 0 and deleted_at is null;
create index stories_list_filter_reads_idx on catalog.stories
    (progress, published_chapter_count, list_reads desc, id desc)
    where review_state = 'approved' and published_chapter_count > 0 and deleted_at is null;
create index stories_list_filter_rating_idx on catalog.stories
    (progress, published_chapter_count, list_rating desc, id desc)
    where review_state = 'approved' and published_chapter_count > 0 and deleted_at is null;
