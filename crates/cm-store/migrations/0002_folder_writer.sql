-- A folder shared with several accounts may be changed by one of them; the others see it
-- read-only. The flag lives on the access row, so losing access also ends writing.
ALTER TABLE folder_access
  ADD COLUMN is_writer INTEGER NOT NULL DEFAULT 0 CHECK (is_writer IN (0, 1));

-- Folders shared before: the account each was shared with first may change it.
UPDATE folder_access AS access SET is_writer = 1
WHERE access.instance_id = (
  SELECT first.instance_id FROM folder_access AS first
  WHERE first.folder_id = access.folder_id
  ORDER BY first.granted_at, first.instance_id
  LIMIT 1
);

CREATE UNIQUE INDEX folder_access_writer ON folder_access(folder_id) WHERE is_writer = 1;
