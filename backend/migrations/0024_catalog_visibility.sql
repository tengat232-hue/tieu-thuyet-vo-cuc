-- Hiding content (CT-04): the state before hiding, so restore returns to
-- exactly that state; the reason of the last hide or takedown; and whether
-- the hiding is a takedown, which only an admin may undo.
alter table catalog.stories
    add column hidden_from catalog.review_state,
    add column hidden_reason text,
    add column taken_down boolean not null default false;

alter table catalog.chapters
    add column hidden_from catalog.chapter_state,
    add column hidden_reason text,
    add column taken_down boolean not null default false;
