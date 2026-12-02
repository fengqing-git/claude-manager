-- Owner decisions of 2026-11-30 (docs/role-teams.md): 監工 lands a goal whose final checks passed
-- unless the team asks it to ask first, proposes each goal's lineup, and the person can pause
-- all 協作 work at once. Every default keeps today's behaviour for existing teams.

-- 合併前問我: 監工 asks the person before it lands a goal.
ALTER TABLE teams ADD COLUMN ask_before_landing INTEGER NOT NULL DEFAULT 0
  CHECK (ask_before_landing IN (0, 1));

-- Lineup proposals (陣容提案): what 監工 proposed (JSON the daemon writes and checks) and what
-- was decided. The state and when it was decided are columns; the body says what was applied.
CREATE TABLE team_lineups (
  id TEXT PRIMARY KEY CHECK (length(id) = 6 AND substr(id, 1, 1) = 'l'),
  team_id TEXT NOT NULL REFERENCES teams(id) ON DELETE CASCADE,
  goal_id TEXT REFERENCES team_goals(id) ON DELETE CASCADE,
  conversation TEXT CHECK (conversation IS NULL OR length(conversation) <= 128),
  body TEXT NOT NULL CHECK (length(CAST(body AS BLOB)) <= 65536),
  state TEXT NOT NULL CHECK (state IN ('pending', 'applied', 'dismissed', 'superseded')),
  decided_by TEXT CHECK (decided_by IS NULL OR decided_by IN ('user', 'lead')),
  created_at INTEGER NOT NULL,
  decided_at INTEGER
) STRICT;
CREATE INDEX team_lineups_team ON team_lineups(team_id, created_at);

-- 全部暫停: one row while all 協作 work is paused, and the tasks that pause paused (which
-- resuming resumes, and no others). A task's row goes with the task.
CREATE TABLE team_pause (
  id INTEGER PRIMARY KEY CHECK (id = 1),
  since INTEGER NOT NULL
) STRICT;
CREATE TABLE team_pause_held (
  job_id TEXT PRIMARY KEY
) STRICT, WITHOUT ROWID;
