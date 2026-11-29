-- Every account a folder is shared with may change it, unless the folder is read-only for
-- that account. Upgrading keeps what each account could do: only the one writer kept writing.
ALTER TABLE folder_access
  ADD COLUMN is_read_only INTEGER NOT NULL DEFAULT 0 CHECK (is_read_only IN (0, 1));

UPDATE folder_access SET is_read_only = 1 - is_writer;

DROP INDEX folder_access_writer;
ALTER TABLE folder_access DROP COLUMN is_writer;
