-- When a task's latest run started and ended (Unix milliseconds); the time it took is what
-- the app shows, not the time since the task was created.
ALTER TABLE team_jobs ADD COLUMN run_started_at INTEGER;
ALTER TABLE team_jobs ADD COLUMN run_ended_at INTEGER;
