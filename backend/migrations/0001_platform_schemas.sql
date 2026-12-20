-- One schema per module (ADR-035). VERIFY BRANCH ONLY.
create schema if not exists identity;
create schema if not exists catalog;
create schema if not exists library;
create schema if not exists community;
create schema if not exists stats;
create schema if not exists discovery;
create schema if not exists moderation;
create schema if not exists governance;
create schema if not exists notify;
create schema if not exists media;
create schema if not exists platform;

do $$
begin
  if exists (select from pg_roles where rolname = 'vocuc_app') then
    grant usage on schema identity, catalog, library, community, stats, discovery,
      moderation, governance, notify, media, platform to vocuc_app;
  end if;
end $$;
