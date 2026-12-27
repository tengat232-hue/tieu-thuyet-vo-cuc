-- One effect per event and per request (PL-02, ALGORITHMS-R1 section 4).
-- The daily cleanup (jobs.cleanup) removes old rows of both tables.

-- An event that a handler has dealt with. Kept for 30 days: longer than any job lives.
create table platform.handled_events (
    handler text not null,
    event_id uuid not null,
    handled_at timestamptz not null default now(),
    primary key (handler, event_id)
);
create index handled_events_age_idx on platform.handled_events (handled_at);

-- The answer to a request with an Idempotency-Key. Kept for 24 hours.
-- response_body: JSON as text, because jsonb refuses some valid strings and changes the order of
-- the keys. It is null only inside the transaction that works on the request.
create table platform.idempotency_keys (
    user_id uuid not null,
    key text not null check (length(key) between 1 and 64),
    request_hash bytea not null,
    response_body text,
    created_at timestamptz not null default now(),
    primary key (user_id, key)
);
create index idempotency_keys_age_idx on platform.idempotency_keys (created_at);
