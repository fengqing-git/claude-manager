-- Whose sign-in Claude Code works with (docs/engines.md): the account's setting, and a 協作
-- member card's own choice (NULL follows the account's).
ALTER TABLE instances ADD COLUMN engine TEXT NOT NULL DEFAULT 'auto'
  CHECK (engine IN ('auto', 'cli', 'desktop'));
ALTER TABLE crew_members ADD COLUMN engine TEXT
  CHECK (engine IS NULL OR engine IN ('cli', 'desktop'));

-- The account's sign-ins as last read from its Linux, as ClaudeEngines JSON, for while it is
-- stopped. Addresses only, never a token.
CREATE TABLE engine_sign_ins (
  instance_id TEXT PRIMARY KEY REFERENCES instances(id) ON DELETE CASCADE,
  seen TEXT NOT NULL CHECK (length(CAST(seen AS BLOB)) <= 4096)
) STRICT;

-- The engine a conversation chose itself, by Claude Code's session id; none follows the account.
CREATE TABLE conversation_engines (
  instance_id TEXT NOT NULL REFERENCES instances(id) ON DELETE CASCADE,
  session_id TEXT NOT NULL CHECK (length(session_id) = 36),
  engine TEXT NOT NULL CHECK (engine IN ('cli', 'desktop')),
  PRIMARY KEY (instance_id, session_id)
) STRICT;
