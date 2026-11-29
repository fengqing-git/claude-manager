-- A phone's notification preferences whole (docs/daemon-chat/remote.md, 通知), so that a restart
-- keeps them: failures apart from needs-you, and whether a notification says what is asked. A
-- row from before keeps what the daemon made of it: failures with needs-you, without detail.
ALTER TABLE remote_phones ADD COLUMN notify_failed INTEGER NOT NULL DEFAULT 1
  CHECK (notify_failed IN (0, 1));
ALTER TABLE remote_phones ADD COLUMN notify_detailed INTEGER NOT NULL DEFAULT 0
  CHECK (notify_detailed IN (0, 1));
UPDATE remote_phones SET notify_failed = notify_needs_you;
