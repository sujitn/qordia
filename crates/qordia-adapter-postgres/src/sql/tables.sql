-- Makes the tables, if they are not there. `@qordia/storage-postgres` runs this, and every file
-- here, too, from code that `cargo xtask codegen` writes, so both services can share a database. Keys sort by their bytes.
-- `service` has one row. Services that start at once wait for each other, and a role that may not
-- create tables can open a database whose tables are made.
BEGIN;
SELECT pg_advisory_xact_lock(7340632);
DO $$
BEGIN
  IF to_regclass('documents') IS NULL THEN
    CREATE TABLE documents (
      place text COLLATE "C" NOT NULL,
      key text COLLATE "C" NOT NULL,
      etag text NOT NULL,
      document text NOT NULL,
      PRIMARY KEY (place, key)
    );
  END IF;
  IF to_regclass('service') IS NULL THEN
    CREATE TABLE service (
      row boolean PRIMARY KEY DEFAULT true CHECK (row),
      id text NOT NULL DEFAULT gen_random_uuid()
    );
  END IF;
  IF NOT EXISTS (SELECT FROM service) THEN
    INSERT INTO service DEFAULT VALUES;
  END IF;
END
$$;
COMMIT;
