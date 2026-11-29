-- Accounts whose Linux this computer's own ssh may reach. Off until turned on for an
-- account: created, imported and restored accounts start without a row.
CREATE TABLE ssh_access (
  instance_id TEXT PRIMARY KEY REFERENCES instances(id) ON DELETE CASCADE,
  created_at INTEGER NOT NULL
) STRICT, WITHOUT ROWID;
