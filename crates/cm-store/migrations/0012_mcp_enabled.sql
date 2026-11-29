-- Servers that stay off for an account until turned on, by the server's stable id: Claude
-- Manager's own `host` server, which gives the account's Linux control of this computer.
CREATE TABLE mcp_enabled (
  server_id TEXT NOT NULL,
  instance_id TEXT NOT NULL REFERENCES instances(id) ON DELETE CASCADE,
  PRIMARY KEY (server_id, instance_id)
) STRICT, WITHOUT ROWID;
CREATE INDEX mcp_enabled_instance ON mcp_enabled(instance_id);
