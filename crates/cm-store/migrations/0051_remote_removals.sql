-- Phones that signed in to the member with this computer's QR code but never paired: refused,
-- cancelled, timed out, given up or in a clash of two requests. The daemon asks the account
-- server to remove each one until it has, across restarts (docs/daemon-chat/remote.md,
-- 〈配對流程〉). Only for the member `user_id`; signing out or another member drops them.
CREATE TABLE IF NOT EXISTS remote_removals (
  device_id TEXT PRIMARY KEY CHECK (length(device_id) = 36),
  user_id TEXT NOT NULL CHECK (length(CAST(user_id AS BLOB)) BETWEEN 1 AND 128),
  added_at INTEGER NOT NULL,
  attempts INTEGER NOT NULL DEFAULT 0 CHECK (attempts >= 0)
) STRICT;
