-- Reference for the proof of the CN-03 pack. Never merged.
create table moderation.moderation_cases (
    id uuid primary key,
    kind text not null
        check (kind in ('story_review', 'content_report', 'user_report', 'copyright')),
    target_type text not null check (target_type in ('story', 'chapter', 'comment', 'user')),
    target_id uuid not null,
    state text not null default 'open'
        check (state in ('open', 'in_review', 'resolved', 'dismissed')),
    sla_minutes int not null,
    due_at timestamptz not null,
    report_count int not null default 0 check (report_count >= 0),
    assigned_to uuid,
    locked_until timestamptz,
    lease_token uuid,
    decision text,
    decision_reason text,
    decision_note text,
    decided_by uuid,
    decided_at timestamptz,
    created_at timestamptz not null default now()
);
create unique index moderation_cases_open_idx on moderation.moderation_cases
    (target_type, target_id) where state in ('open', 'in_review');
create index moderation_cases_due_idx on moderation.moderation_cases (due_at, id)
    where state in ('open', 'in_review');
create table moderation.reports (
    id uuid primary key,
    case_id uuid not null references moderation.moderation_cases (id),
    reporter_id uuid not null,
    reason text not null check (reason in ('spam', 'harassment', 'hate', 'violence', 'sexual',
        'minors', 'copyright', 'other')),
    details text,
    created_at timestamptz not null default now(),
    unique (case_id, reporter_id)
);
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
create index sanctions_active_idx on moderation.sanctions (user_id) where revoked_at is null;
