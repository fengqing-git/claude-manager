-- Automatic dispatch in role-based teams, phase 3 (docs/team-dispatch.md〈第 3 階段〉): each
-- worker's record per model class and kind of work, each goal's acceptance matrix and its latest
-- results, and a team's daily run hours and tasks per goal. Nothing reads them until the
-- scheduler does; every default keeps today's behaviour.

-- A team's budgets (團隊檔案 › 調度). NULL: no limit.
ALTER TABLE teams ADD COLUMN daily_run_hours INTEGER
  CHECK (daily_run_hours IS NULL OR daily_run_hours BETWEEN 1 AND 1000);
ALTER TABLE teams ADD COLUMN goal_max_tasks INTEGER
  CHECK (goal_max_tasks IS NULL OR goal_max_tasks BETWEEN 1 AND 2000);

-- What a worker's finished team tasks say about it, per model class and kind (成績), in every
-- team. Counts are thousandths of a task (or round), decayed by whole days up to decayed_at
-- (half after 30 days); seconds are the decayed run time of accepted tasks; count is never
-- decayed. A record not added to for 180 days is dropped.
CREATE TABLE team_outcomes (
  instance_id TEXT REFERENCES instances(id) ON DELETE CASCADE,
  agent_id TEXT REFERENCES host_agents(id) ON DELETE CASCADE,
  class TEXT NOT NULL CHECK (length(class) BETWEEN 1 AND 32),
  kind TEXT NOT NULL CHECK (length(kind) BETWEEN 1 AND 32),
  tasks INTEGER NOT NULL CHECK (tasks >= 0),
  accepted INTEGER NOT NULL CHECK (accepted >= 0),
  first_pass INTEGER NOT NULL CHECK (first_pass >= 0),
  rounds INTEGER NOT NULL CHECK (rounds >= 0),
  seconds INTEGER NOT NULL CHECK (seconds >= 0),
  count INTEGER NOT NULL CHECK (count >= 0),
  decayed_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL,
  CHECK ((instance_id IS NULL) <> (agent_id IS NULL))
) STRICT;
CREATE UNIQUE INDEX team_outcomes_account ON team_outcomes(instance_id, class, kind)
  WHERE instance_id IS NOT NULL;
CREATE UNIQUE INDEX team_outcomes_agent ON team_outcomes(agent_id, class, kind)
  WHERE agent_id IS NOT NULL;

-- A goal's acceptance matrix (驗收矩陣): one row a cell, in order. Who set it and when are the
-- same on every row of a goal.
CREATE TABLE team_goal_matrix (
  goal_id TEXT NOT NULL REFERENCES team_goals(id) ON DELETE CASCADE,
  platform TEXT NOT NULL CHECK (platform IN ('linux', 'mac', 'windows')),
  check_id TEXT NOT NULL CHECK (length(check_id) BETWEEN 1 AND 32),
  position INTEGER NOT NULL CHECK (position BETWEEN 0 AND 15),
  set_by TEXT NOT NULL CHECK (set_by IN ('user', 'leader')),
  updated_at INTEGER NOT NULL,
  PRIMARY KEY (goal_id, platform, check_id)
) STRICT, WITHOUT ROWID;
CREATE UNIQUE INDEX team_goal_matrix_position ON team_goal_matrix(goal_id, position);

-- The latest final acceptance of a goal with a matrix, one row a cell that ran, in the order it
-- ran (the matrix's cells, then the project's final checks no cell names).
CREATE TABLE team_matrix_results (
  goal_id TEXT NOT NULL REFERENCES team_goals(id) ON DELETE CASCADE,
  platform TEXT NOT NULL CHECK (platform IN ('linux', 'mac', 'windows')),
  check_id TEXT NOT NULL CHECK (length(check_id) BETWEEN 1 AND 32),
  position INTEGER NOT NULL CHECK (position BETWEEN 0 AND 63),
  outcome TEXT NOT NULL CHECK (outcome IN ('passed', 'failed', 'timed_out', 'did_not_run')),
  exit_code INTEGER,
  output TEXT NOT NULL DEFAULT '' CHECK (length(CAST(output AS BLOB)) <= 2048),
  checked_commit TEXT NOT NULL CHECK (length(checked_commit) IN (40, 64)),
  started_at INTEGER NOT NULL,
  ended_at INTEGER NOT NULL,
  PRIMARY KEY (goal_id, platform, check_id)
) STRICT, WITHOUT ROWID;
