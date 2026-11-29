-- The models an account's Claude Code offered when it was last asked (JSON array of
-- `{id, label, description?, efforts, defaultEffort?, isDefault}`), so a main account can pick
-- one per task while the account's Linux is not running. Only the model list is kept.
CREATE TABLE team_account_models (
  instance_id TEXT PRIMARY KEY REFERENCES instances(id) ON DELETE CASCADE,
  models TEXT NOT NULL,
  read_at INTEGER NOT NULL
) STRICT, WITHOUT ROWID;
