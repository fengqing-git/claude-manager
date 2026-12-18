-- Granted sessions (docs/plugins.md〈授權會話〉): who used Claude Manager on this computer through
-- an official plugin, and when. One row each, written as the session goes on; never what they
-- did, only the names of the methods they were refused. Kept for 90 days and at most 1,000 rows.
CREATE TABLE plugin_grants (
  seq INTEGER PRIMARY KEY,
  id TEXT NOT NULL UNIQUE CHECK (length(id) = 36),
  plugin_id TEXT NOT NULL CHECK (length(plugin_id) BETWEEN 1 AND 64),
  slug TEXT NOT NULL CHECK (length(slug) BETWEEN 1 AND 64),
  -- The plugin's name then, so that the row still reads once the plugin is gone.
  name TEXT NOT NULL CHECK (length(name) <= 200),
  peer_label TEXT NOT NULL CHECK (length(peer_label) BETWEEN 1 AND 200),
  requested_at INTEGER NOT NULL,
  allowed_at INTEGER,
  started_at INTEGER,
  ended_at INTEGER,
  reason TEXT CHECK (reason IS NULL OR length(reason) BETWEEN 1 AND 32),
  connections INTEGER NOT NULL DEFAULT 0 CHECK (connections >= 0),
  CHECK ((ended_at IS NULL) = (reason IS NULL))
) STRICT;

CREATE INDEX plugin_grants_by_time ON plugin_grants (requested_at);

-- How often a session was refused each method: the method's name, or its group such as
-- `plugin.*` when there is no such method.
CREATE TABLE plugin_grant_refusals (
  grant_seq INTEGER NOT NULL REFERENCES plugin_grants(seq) ON DELETE CASCADE,
  method TEXT NOT NULL CHECK (length(method) BETWEEN 1 AND 64),
  count INTEGER NOT NULL CHECK (count > 0),
  PRIMARY KEY (grant_seq, method)
) STRICT, WITHOUT ROWID;
