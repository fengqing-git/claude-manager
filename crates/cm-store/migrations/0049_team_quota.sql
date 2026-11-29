-- How much Claude usage each account that takes tasks has left, as its Claude Code last said
-- (docs/delegation.md〈額度與自動調度〉): one row per window kind Claude Code names
-- (`five_hour`, `seven_day`, `seven_day_opus`…).
CREATE TABLE team_quota (
  instance_id TEXT NOT NULL REFERENCES instances(id) ON DELETE CASCADE,
  kind TEXT NOT NULL CHECK (length(kind) BETWEEN 1 AND 64),
  used_percent INTEGER CHECK (used_percent BETWEEN 0 AND 100),
  resets_at INTEGER,
  is_limited INTEGER NOT NULL DEFAULT 0 CHECK (is_limited IN (0, 1)),
  observed_at INTEGER NOT NULL,
  PRIMARY KEY (instance_id, kind)
) STRICT;

-- The worker a task left (team.reassign, or a weekly limit): the scheduler gives the task to
-- someone else while anyone else can take it. `account:<uuid>` or `agent:<id>`.
ALTER TABLE team_jobs ADD COLUMN avoid_worker TEXT;
