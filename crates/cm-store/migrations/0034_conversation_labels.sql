-- What the app keeps about an account's conversations beside Claude Code's own files: a title
-- the person gave one, and when it was pinned to the top of the list. Keyed by Claude Code's
-- session id; a row with neither goes away, and every row goes with its account.
CREATE TABLE conversation_labels (
  instance_id TEXT NOT NULL REFERENCES instances(id) ON DELETE CASCADE,
  session_id TEXT NOT NULL,
  title TEXT,
  pinned_at INTEGER,
  updated_at INTEGER NOT NULL,
  PRIMARY KEY (instance_id, session_id),
  CHECK (title IS NOT NULL OR pinned_at IS NOT NULL)
) STRICT, WITHOUT ROWID;
