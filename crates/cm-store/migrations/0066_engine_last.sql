-- The engine each conversation last ran with, by Claude Code's session id: what it goes on with
-- while it chose none itself (docs/engines.md).
CREATE TABLE conversation_last_engines (
  instance_id TEXT NOT NULL REFERENCES instances(id) ON DELETE CASCADE,
  session_id TEXT NOT NULL CHECK (length(session_id) = 36),
  engine TEXT NOT NULL CHECK (engine IN ('cli', 'desktop')),
  PRIMARY KEY (instance_id, session_id)
) STRICT;

-- A sign-in of Claude Desktop's account in Claude Code's own place whose result nobody has
-- verified yet: until then it is not Claude Code's.
CREATE TABLE engine_unverified (
  instance_id TEXT PRIMARY KEY REFERENCES instances(id) ON DELETE CASCADE,
  email TEXT NOT NULL CHECK (length(CAST(email AS BLOB)) BETWEEN 1 AND 254)
) STRICT;
