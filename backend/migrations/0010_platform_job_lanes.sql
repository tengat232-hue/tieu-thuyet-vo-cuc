-- Job lanes and merged jobs (PL-01, ALGORITHMS-R1 section 2).
-- lane: 0 urgent, 1 normal, 2 heavy. run_again: a request came while the job ran.
-- attempt_base: value of attempts when the current request started; attempts is the
-- fencing token and never goes back.
alter table platform.jobs
    add column lane smallint not null default 1,
    add column run_again boolean not null default false,
    add column attempt_base int not null default 0;

create index jobs_claim_idx on platform.jobs (lane, run_at, id) where finished_at is null;
drop index platform.jobs_pending_idx;
