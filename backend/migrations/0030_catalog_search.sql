-- Search (CT-05): the indexes of `story_search`. Words, beginnings of titles, and the
-- most popular stories first.
create index story_search_doc_idx on catalog.story_search using gin (doc);
create index story_search_title_idx on catalog.story_search (title_norm text_pattern_ops);
create index story_search_popular_idx on catalog.story_search (popularity desc, story_id desc);
