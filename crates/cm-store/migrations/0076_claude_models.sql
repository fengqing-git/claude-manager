-- What each account's Claude Code last said it offers (docs/engines.md), as the daemon's own
-- JSON: one for its own place and one for its second place, for while Linux is stopped.
CREATE TABLE claude_models (
  instance_id TEXT NOT NULL REFERENCES instances(id) ON DELETE CASCADE,
  engine TEXT NOT NULL CHECK (engine IN ('cli', 'desktop')),
  seen TEXT NOT NULL CHECK (length(CAST(seen AS BLOB)) <= 262144),
  PRIMARY KEY (instance_id, engine)
) STRICT;
