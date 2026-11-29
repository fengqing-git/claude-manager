-- MCP servers added in Claude Manager. `transport` is JSON without the values of secrets,
-- which live in the keychain.
CREATE TABLE mcp_servers (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL UNIQUE,
  transport TEXT NOT NULL,
  has_secrets INTEGER NOT NULL DEFAULT 0 CHECK (has_secrets IN (0, 1)),
  created_at INTEGER NOT NULL
) STRICT;

-- MCP servers turned off for an account, by the server's stable id. The server may be gone
-- from the computer's configuration; the row then waits for it to come back.
CREATE TABLE mcp_disabled (
  server_id TEXT NOT NULL,
  instance_id TEXT NOT NULL REFERENCES instances(id) ON DELETE CASCADE,
  PRIMARY KEY (server_id, instance_id)
) STRICT, WITHOUT ROWID;
CREATE INDEX mcp_disabled_instance ON mcp_disabled(instance_id);
