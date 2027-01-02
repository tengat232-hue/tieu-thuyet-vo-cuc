-- Moderation base (CN-03): every problem is one case with a deadline;
-- the queue is ordered by `due_at` (ALGORITHMS-R1 section 16).
-- vocuc_readonly gets nothing here (migration 0012).

create table moderation.moderation_cases (
    id uuid primary key,
    kind text not null
        check (kind in ('story_review', 'content_report', 'user_report', 'copyright')),
    target_type text not null
        check (target_type in ('story', 'chapter', 'comment', 'user')),
    target_id uuid not null,
    state text not null default 'open'
        check (state in ('open', 'in_review', 'resolved', 'dismissed')),
    sla_minutes integer not null,
    due_at timestamptz not null,
    report_count integer not null default 0 check (report_count >= 0),
    assigned_to uuid,
    locked_until timestamptz,
    lease_token uuid,
    decision text check (decision in
        ('approve', 'reject', 'hide', 'restore', 'dismiss', 'takedown')),
    decision_reason text check (decision_reason in
        ('spam', 'harassment', 'hate', 'violence', 'sexual', 'minors',
         'copyright', 'not_ready', 'wrong_info', 'other')),
    decision_note text,
    decided_by uuid,
    decided_at timestamptz,
    created_at timestamptz not null default now()
);
-- One open case per target, whatever arrives in parallel.
create unique index moderation_cases_open_target_idx
    on moderation.moderation_cases (target_type, target_id)
    where state in ('open', 'in_review');
create index moderation_cases_due_idx
    on moderation.moderation_cases (due_at, id)
    where state in ('open', 'in_review');

create table moderation.reports (
    id uuid primary key,
    case_id uuid not null references moderation.moderation_cases (id),
    reporter_id uuid not null,
    reason text not null check (reason in
        ('spam', 'harassment', 'hate', 'violence', 'sexual', 'minors',
         'copyright', 'other')),
    details text,
    created_at timestamptz not null default now(),
    unique (case_id, reporter_id)
);

-- The contact data may be null: it is removed 2 years after the case ends.
create table moderation.takedown_requests (
    id uuid primary key,
    claimant_name text,
    claimant_email text,
    work_title text not null,
    urls text[] not null,
    statement text not null,
    case_id uuid references moderation.moderation_cases (id),
    created_at timestamptz not null default now()
);

create table moderation.sanctions (
    id uuid primary key,
    user_id uuid not null,
    kind text not null check (kind in ('suspend', 'ban')),
    reason text not null,
    starts_at timestamptz not null default now(),
    ends_at timestamptz,
    created_by uuid not null,
    revoked_at timestamptz,
    revoked_by uuid
);
create index sanctions_user_idx
    on moderation.sanctions (user_id) where revoked_at is null;
