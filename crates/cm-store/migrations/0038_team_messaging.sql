-- A delegated task is a child of the main account's conversation that handed it out
-- (docs/delegation.md〈主帳號與協作對象互傳訊息〉): its Claude Code session id, once the app
-- said which. What that conversation should hear of the task waits in team_notifications
-- until the app delivers it.
ALTER TABLE team_jobs ADD COLUMN parent_conversation TEXT;

-- No foreign key to team_jobs: tasks are saved with INSERT OR REPLACE, which would delete
-- them. Deleting a task deletes its notifications explicitly.
CREATE TABLE team_notifications (
  id INTEGER PRIMARY KEY,
  job_id TEXT NOT NULL,
  leader_id TEXT NOT NULL REFERENCES instances(id) ON DELETE CASCADE,
  kind TEXT NOT NULL CHECK (kind IN ('finished', 'failed', 'paused', 'cancelled', 'message')),
  text TEXT NOT NULL,
  created_at INTEGER NOT NULL
) STRICT;
CREATE INDEX team_notifications_job ON team_notifications(job_id);
