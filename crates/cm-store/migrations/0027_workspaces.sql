-- Each account's own folder on this computer ("This computer" in the app), which the daemon
-- makes and shares with that account only. The path stays when the account is renamed; the
-- row goes with the account, while the folder and its files stay on disk.
CREATE TABLE workspaces (
  instance_id TEXT PRIMARY KEY REFERENCES instances(id) ON DELETE CASCADE,
  path TEXT NOT NULL UNIQUE,
  created_at INTEGER NOT NULL
) STRICT, WITHOUT ROWID;
