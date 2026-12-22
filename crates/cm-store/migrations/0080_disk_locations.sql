-- The folders outside the data folder that hold accounts' Linux disks (docs/data-model.md), each
-- by the id in its own location.json. An account without one has its disk in the data folder.
CREATE TABLE disk_locations (
  id TEXT PRIMARY KEY,
  path TEXT NOT NULL UNIQUE,
  created_at INTEGER NOT NULL
) STRICT;

ALTER TABLE instances ADD COLUMN disk_location_id TEXT REFERENCES disk_locations(id);

-- A disk on its way from one folder to another, one at most for each account; no location is the
-- data folder. Up to 'switching' the account still has the disk it came with, from 'confirming'
-- the new one.
CREATE TABLE disk_moves (
  instance_id TEXT PRIMARY KEY REFERENCES instances(id) ON DELETE CASCADE,
  move_id TEXT NOT NULL,
  from_location_id TEXT REFERENCES disk_locations(id),
  to_location_id TEXT REFERENCES disk_locations(id),
  step TEXT NOT NULL CHECK (step IN ('holding', 'checking', 'copying', 'verifying', 'switching',
    'confirming', 'removing_old')),
  started_at INTEGER NOT NULL,
  total_bytes INTEGER CHECK (total_bytes >= 0),
  error TEXT,
  CHECK (from_location_id IS NOT to_location_id)
) STRICT;

-- What accounts deleted while the folder with their disks was away left in it: `folder` is its name
-- there, and `path` where that folder was. Kept when all data is removed, and deliberately tied to
-- no other table: neither the account nor the folder has to be known any more.
CREATE TABLE disk_leftovers (
  location_id TEXT NOT NULL,
  folder TEXT NOT NULL,
  instance_id TEXT NOT NULL,
  move_id TEXT,
  path TEXT NOT NULL,
  account TEXT NOT NULL,
  deleted_at INTEGER NOT NULL,
  PRIMARY KEY (location_id, folder)
) STRICT;
