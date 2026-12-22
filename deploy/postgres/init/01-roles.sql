-- Runs once, on an empty volume, as superuser in database vocuc (M0-20, DATA-MODEL §12).
\set ON_ERROR_STOP on
\getenv migrator VOCUC_MIGRATOR_PASSWORD
\getenv app VOCUC_APP_PASSWORD
\getenv readonly VOCUC_READONLY_PASSWORD

create role vocuc_migrator login password :'migrator';
create role vocuc_app login password :'app';
create role vocuc_readonly login password :'readonly';

alter database vocuc owner to vocuc_migrator;
alter default privileges for role vocuc_migrator
    grant select, insert, update, delete on tables to vocuc_app;
alter default privileges for role vocuc_migrator
    grant usage, select on sequences to vocuc_app;
alter role vocuc_app set statement_timeout = '5s';
grant pg_read_all_data to vocuc_readonly;
