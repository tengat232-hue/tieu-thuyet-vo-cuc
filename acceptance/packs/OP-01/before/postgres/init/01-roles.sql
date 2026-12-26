-- Database roles (M0-20, DATA-MODEL §12). Run once by the postgres
-- image as superuser postgres in database vocuc; passwords come from
-- the environment, never from this file.
\getenv migrator_password VOCUC_MIGRATOR_PASSWORD
\getenv app_password VOCUC_APP_PASSWORD
\getenv readonly_password VOCUC_READONLY_PASSWORD

CREATE ROLE vocuc_migrator LOGIN PASSWORD :'migrator_password';
CREATE ROLE vocuc_app LOGIN PASSWORD :'app_password';
CREATE ROLE vocuc_readonly LOGIN PASSWORD :'readonly_password';

ALTER DATABASE vocuc OWNER TO vocuc_migrator;
ALTER ROLE vocuc_app SET statement_timeout = '5s';

-- Everything the migrator creates later: app may read/write rows,
-- readonly may only read. Migrations never grant table rights.
ALTER DEFAULT PRIVILEGES FOR ROLE vocuc_migrator
  GRANT SELECT, INSERT, UPDATE, DELETE ON TABLES TO vocuc_app;
ALTER DEFAULT PRIVILEGES FOR ROLE vocuc_migrator
  GRANT USAGE, SELECT ON SEQUENCES TO vocuc_app;
ALTER DEFAULT PRIVILEGES FOR ROLE vocuc_migrator
  GRANT SELECT ON TABLES TO vocuc_readonly;
ALTER DEFAULT PRIVILEGES FOR ROLE vocuc_migrator
  GRANT USAGE ON SCHEMAS TO vocuc_app, vocuc_readonly;

-- sqlx migration table, created here (by postgres, so no default
-- privileges apply) with the sqlx 0.8.6 definition; the app may only
-- read it, which vocuc check and /ready need.
CREATE TABLE public._sqlx_migrations (
  version BIGINT PRIMARY KEY,
  description TEXT NOT NULL,
  installed_on TIMESTAMPTZ NOT NULL DEFAULT now(),
  success BOOLEAN NOT NULL,
  checksum BYTEA NOT NULL,
  execution_time BIGINT NOT NULL
);
ALTER TABLE public._sqlx_migrations OWNER TO vocuc_migrator;
GRANT SELECT ON public._sqlx_migrations TO vocuc_app, vocuc_readonly;
