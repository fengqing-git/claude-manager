-- How the person arranged an account's conversation list, beside Claude Code's own files: the
-- order they dragged its project folders into, and which conversation each sub-session was
-- started from, with the title it was given then. Every row goes with its account.
CREATE TABLE conversation_project_order (
  instance_id TEXT NOT NULL REFERENCES instances(id) ON DELETE CASCADE,
  position INTEGER NOT NULL CHECK (position >= 0),
  project TEXT NOT NULL CHECK (length(project) > 0),
  PRIMARY KEY (instance_id, position),
  UNIQUE (instance_id, project)
) STRICT, WITHOUT ROWID;

CREATE TABLE conversation_links (
  instance_id TEXT NOT NULL REFERENCES instances(id) ON DELETE CASCADE,
  session_id TEXT NOT NULL,
  parent_id TEXT NOT NULL,
  title TEXT,
  linked_at INTEGER NOT NULL,
  PRIMARY KEY (instance_id, session_id),
  CHECK (session_id <> parent_id)
) STRICT, WITHOUT ROWID;

CREATE INDEX conversation_links_by_parent ON conversation_links (instance_id, parent_id);
