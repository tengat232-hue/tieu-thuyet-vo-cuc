-- Second factor (ID-03): the last accepted step, recovery codes, and the search of accounts.
-- vocuc_readonly gets nothing here: migration 0012 took away its default right (#306).

alter table identity.users add column mfa_last_step bigint;

create table identity.recovery_codes (
    user_id uuid not null references identity.users (id),
    code_hash bytea not null,
    used_at timestamptz,
    primary key (user_id, code_hash)
);

create index users_handle_prefix_idx
    on identity.users (lower(handle::text) text_pattern_ops);
