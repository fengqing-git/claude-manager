-- Phone remote control (docs/daemon-chat/remote.md). The keychain item `remote:pairings` decides
-- which phones are paired; these rows only describe them for the settings and the rules, and a
-- row without a pairing there is deleted when the daemon starts.
CREATE TABLE remote_phones (
  phone TEXT PRIMARY KEY CHECK (length(phone) = 36),
  device_id TEXT NOT NULL CHECK (length(device_id) = 36),
  name TEXT NOT NULL CHECK (length(CAST(name AS BLOB)) BETWEEN 1 AND 64),
  platform TEXT NOT NULL CHECK (platform IN ('ios', 'android', 'other')),
  app_version TEXT NOT NULL CHECK (length(CAST(app_version AS BLOB)) <= 32),
  paired_at INTEGER NOT NULL,
  confirmed_at INTEGER,
  last_seen_at INTEGER NOT NULL,
  can_answer INTEGER NOT NULL CHECK (can_answer IN (0, 1)),
  can_full_access INTEGER NOT NULL CHECK (can_full_access IN (0, 1)),
  notify_needs_you INTEGER NOT NULL DEFAULT 1 CHECK (notify_needs_you IN (0, 1)),
  notify_finished INTEGER NOT NULL DEFAULT 1 CHECK (notify_finished IN (0, 1)),
  language TEXT CHECK (language IS NULL OR length(language) BETWEEN 1 AND 35),
  push_state TEXT NOT NULL DEFAULT 'unknown'
    CHECK (push_state IN ('unknown', 'registered', 'unregistered')),
  is_signed_out INTEGER NOT NULL DEFAULT 0 CHECK (is_signed_out IN (0, 1))
) STRICT;

-- What phones did here and what happened to pairings: kinds and ids only, never content. Kept
-- for 90 days and at most 10,000 rows.
CREATE TABLE remote_audit (
  id INTEGER PRIMARY KEY,
  at INTEGER NOT NULL,
  phone TEXT CHECK (phone IS NULL OR length(phone) = 36),
  action TEXT NOT NULL CHECK (length(action) BETWEEN 1 AND 32),
  instance_id TEXT CHECK (instance_id IS NULL OR length(instance_id) <= 64),
  conversation TEXT CHECK (conversation IS NULL OR length(conversation) <= 64),
  outcome TEXT NOT NULL CHECK (outcome IN ('succeeded', 'refused', 'failed'))
) STRICT;

CREATE INDEX remote_audit_by_phone ON remote_audit (phone, at DESC, id DESC);
CREATE INDEX remote_audit_by_time ON remote_audit (at);
