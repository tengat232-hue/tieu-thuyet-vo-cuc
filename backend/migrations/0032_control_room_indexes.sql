-- ST-02: the control room reads the newest chapters, accounts and decisions by time.
-- Small tables: each index is built well within the 0.5 s of M0-04a.
lock table catalog.chapters, identity.users, moderation.moderation_cases in share mode;

create index chapters_published_idx on catalog.chapters (published_at, id)
    where state = 'published';
create index users_created_idx on identity.users (created_at, id);
create index moderation_cases_decided_idx on moderation.moderation_cases (decided_at, id)
    where decision is not null;
