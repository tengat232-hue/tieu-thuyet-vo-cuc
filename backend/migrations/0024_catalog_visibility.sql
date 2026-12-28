-- Reference for the proof of the CT-04 pack. Never merged.
alter table catalog.stories
    add column hidden_from catalog.review_state,
    add column hidden_reason text,
    add column taken_down boolean not null default false;
alter table catalog.chapters
    add column hidden_from catalog.chapter_state,
    add column hidden_reason text,
    add column taken_down boolean not null default false;
