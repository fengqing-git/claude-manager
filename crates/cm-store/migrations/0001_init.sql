CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL) STRICT;
INSERT INTO meta VALUES ('next_slot', '1');

CREATE TABLE proxies (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL UNIQUE COLLATE NOCASE,
  host TEXT NOT NULL,
  port INTEGER NOT NULL CHECK (port BETWEEN 1 AND 65535),
  has_credentials INTEGER NOT NULL DEFAULT 0 CHECK (has_credentials IN (0, 1)),
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
) STRICT;

CREATE TABLE instances (
  id TEXT PRIMARY KEY,
  slot INTEGER NOT NULL UNIQUE CHECK (slot >= 1),
  name TEXT NOT NULL UNIQUE COLLATE NOCASE,
  color TEXT NOT NULL,
  proxy_id TEXT REFERENCES proxies(id) ON DELETE RESTRICT,
  timezone TEXT NOT NULL,
  locale TEXT NOT NULL,
  cpus INTEGER NOT NULL CHECK (cpus >= 1),
  memory_mib INTEGER NOT NULL CHECK (memory_mib >= 2048),
  disk_gib INTEGER NOT NULL CHECK (disk_gib >= 16),
  android_enabled INTEGER NOT NULL DEFAULT 0 CHECK (android_enabled IN (0, 1)),
  share_sessions INTEGER NOT NULL DEFAULT 1 CHECK (share_sessions IN (0, 1)),
  sort_order INTEGER NOT NULL,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
) STRICT;
CREATE INDEX instances_proxy ON instances(proxy_id);

CREATE TABLE folders (
  id TEXT PRIMARY KEY,
  path TEXT NOT NULL UNIQUE,
  file_id TEXT NOT NULL,
  birth_ns INTEGER NOT NULL,
  created_at INTEGER NOT NULL
) STRICT;

CREATE TABLE folder_access (
  folder_id TEXT NOT NULL REFERENCES folders(id) ON DELETE CASCADE,
  instance_id TEXT NOT NULL REFERENCES instances(id) ON DELETE CASCADE,
  granted_at INTEGER NOT NULL,
  PRIMARY KEY (folder_id, instance_id)
) STRICT, WITHOUT ROWID;
CREATE INDEX folder_access_instance ON folder_access(instance_id);

CREATE TABLE preferences (key TEXT PRIMARY KEY, value TEXT NOT NULL) STRICT;

CREATE TABLE license_acceptances (
  license_id TEXT PRIMARY KEY,
  text_sha256 TEXT NOT NULL,
  accepted_at INTEGER NOT NULL
) STRICT;
