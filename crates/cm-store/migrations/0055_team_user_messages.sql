-- What the user tells a helper in Claude Manager also reaches the main account's conversation
-- (docs/delegation.md〈主帳號與協作對象互傳訊息〉): a notification of kind user_message, kept
-- like a helper's message. SQLite cannot change a CHECK, so the table is copied into a new
-- one; nothing refers to it.
CREATE TABLE team_notifications_kinds (
  id INTEGER PRIMARY KEY,
  job_id TEXT NOT NULL,
  leader_id TEXT NOT NULL REFERENCES instances(id) ON DELETE CASCADE,
  kind TEXT NOT NULL CHECK (
    kind IN ('finished', 'failed', 'paused', 'cancelled', 'message', 'user_message')
  ),
  text TEXT NOT NULL,
  created_at INTEGER NOT NULL
) STRICT;
INSERT INTO team_notifications_kinds (id, job_id, leader_id, kind, text, created_at)
  SELECT id, job_id, leader_id, kind, text, created_at FROM team_notifications;
DROP TABLE team_notifications;
ALTER TABLE team_notifications_kinds RENAME TO team_notifications;
CREATE INDEX team_notifications_job ON team_notifications(job_id);
