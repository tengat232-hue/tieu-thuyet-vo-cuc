-- Job lanes and merged jobs (PL-01, ALGORITHMS-R1 section 2).
-- lane: 0 urgent, 1 normal, 2 heavy. run_again: a merged request arrived
-- while the job was running, so it runs once more. attempt_base: attempts
-- is the fencing token and never resets; the attempt number of a run is
-- attempts - attempt_base.
alter table platform.jobs
    add column lane smallint not null default 1,
    add column run_again boolean not null default false,
    add column attempt_base int not null default 0;

update platform.jobs set lane = 0 where kind = 'catalog.revalidate_pages';

create index jobs_lane_idx on platform.jobs (lane, run_at) where finished_at is null;
