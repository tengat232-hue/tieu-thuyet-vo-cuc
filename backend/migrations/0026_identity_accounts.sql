-- Accounts (ID-02): the consent at registration, the book of the mail budget, and the
-- accounts whose 30 days are over. vocuc_readonly gets nothing here (#306).

alter table identity.users
    add column terms_accepted_at timestamptz,
    add column terms_version text;

create table identity.sent_mails (
    id bigint generated always as identity primary key,
    user_id uuid not null references identity.users (id),
    purpose text not null,
    sent_at timestamptz not null
);
create index sent_mails_user_idx on identity.sent_mails (user_id, purpose, sent_at);
create index sent_mails_at_idx on identity.sent_mails (sent_at);

create index users_deletion_due_idx on identity.users (deleted_at)
    where deleted_at is not null and email is not null;
