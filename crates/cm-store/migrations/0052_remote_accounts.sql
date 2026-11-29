-- Phones that look after the accounts (docs/daemon-chat/remote.md, 帳號總覽): the copy of the
-- switch to start and stop accounts (the keychain decides, as for the other switches; off until
-- turned on), and whether a phone wants to hear when an account's usage limit is reached and when
-- it is back. A row from before says no to all three, as its phone, which did not know them,
-- did.
ALTER TABLE remote_phones ADD COLUMN can_start_stop INTEGER NOT NULL DEFAULT 0
  CHECK (can_start_stop IN (0, 1));
ALTER TABLE remote_phones ADD COLUMN notify_quota_reached INTEGER NOT NULL DEFAULT 0
  CHECK (notify_quota_reached IN (0, 1));
ALTER TABLE remote_phones ADD COLUMN notify_quota_restored INTEGER NOT NULL DEFAULT 0
  CHECK (notify_quota_restored IN (0, 1));

-- One usage limit an account reached, per window kind, and whether the phones were told it is
-- back: a reached limit is announced once, its end once, and a restart repeats neither.
CREATE TABLE remote_quota_alerts (
  instance_id TEXT NOT NULL REFERENCES instances(id) ON DELETE CASCADE,
  kind TEXT NOT NULL CHECK (length(kind) BETWEEN 1 AND 64),
  reached_at INTEGER NOT NULL,
  until INTEGER,
  restored_at INTEGER,
  PRIMARY KEY (instance_id, kind)
) STRICT;
