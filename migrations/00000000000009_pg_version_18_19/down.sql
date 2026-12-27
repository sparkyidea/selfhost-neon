-- Postgres cannot drop enum values, so the type is rebuilt. Fails if a v18 or v19 project still exists.
ALTER TYPE pg_version RENAME TO pg_version_old;
CREATE TYPE pg_version AS ENUM ('v14', 'v15', 'v16', 'v17');
ALTER TABLE projects ALTER COLUMN pg_version DROP DEFAULT;
ALTER TABLE projects ALTER COLUMN pg_version TYPE pg_version USING pg_version::text::pg_version;
ALTER TABLE projects ALTER COLUMN pg_version SET DEFAULT 'v17';
DROP TYPE pg_version_old;
