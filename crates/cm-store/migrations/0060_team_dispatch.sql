-- Automatic dispatch in role-based teams, phase 1 (docs/team-dispatch.md). Every default keeps
-- today's behaviour: nothing reads these until the scheduler and 監工's tools do.

-- A team's dispatch policy (團隊檔案 › 調度), with the owner's defaults (2026-11-28).
ALTER TABLE teams ADD COLUMN dispatch_cost TEXT NOT NULL DEFAULT 'balanced'
  CHECK (dispatch_cost IN ('saving', 'balanced', 'quality'));
ALTER TABLE teams ADD COLUMN allow_borrowing INTEGER NOT NULL DEFAULT 1
  CHECK (allow_borrowing IN (0, 1));
ALTER TABLE teams ADD COLUMN cross_review TEXT NOT NULL DEFAULT 'risky_or_large'
  CHECK (cross_review IN ('off', 'risky_or_large', 'all'));
ALTER TABLE teams ADD COLUMN lead_does_small INTEGER NOT NULL DEFAULT 1
  CHECK (lead_does_small IN (0, 1));
ALTER TABLE teams ADD COLUMN lead_max_minutes INTEGER NOT NULL DEFAULT 10
  CHECK (lead_max_minutes BETWEEN 1 AND 60);
-- NULL: no cap but the assignments' and accounts' own.
ALTER TABLE teams ADD COLUMN max_running INTEGER
  CHECK (max_running IS NULL OR max_running BETWEEN 1 AND 1024);

-- The kinds of work a role covers, a JSON array of WorkKind names, main kind first. NULL is the
-- preset's own (none for a role the person added).
ALTER TABLE team_roles ADD COLUMN kinds TEXT
  CHECK (kinds IS NULL OR length(kinds) <= 1024);

-- The person's own profile of a worker, in every team: strengths (a JSON array of WorkKind
-- names) and cost. NULL keeps the default of its engine and model.
CREATE TABLE team_worker_profiles (
  instance_id TEXT REFERENCES instances(id) ON DELETE CASCADE,
  agent_id TEXT REFERENCES host_agents(id) ON DELETE CASCADE,
  strengths TEXT CHECK (strengths IS NULL OR length(strengths) <= 1024),
  cost TEXT CHECK (cost IS NULL OR cost IN ('low', 'medium', 'high')),
  updated_at INTEGER NOT NULL,
  CHECK ((instance_id IS NULL) <> (agent_id IS NULL)),
  CHECK (strengths IS NOT NULL OR cost IS NOT NULL)
) STRICT;
CREATE UNIQUE INDEX team_worker_profiles_account ON team_worker_profiles(instance_id)
  WHERE instance_id IS NOT NULL;
CREATE UNIQUE INDEX team_worker_profiles_agent ON team_worker_profiles(agent_id)
  WHERE agent_id IS NOT NULL;

-- Usage limits an agent's own CLI reported, kept 7 days: the scheduler estimates an agent's
-- usage left from them instead of taking every agent as rested.
CREATE TABLE team_agent_limits (
  agent_id TEXT NOT NULL REFERENCES host_agents(id) ON DELETE CASCADE,
  at INTEGER NOT NULL,
  resets_at INTEGER,
  quota_window TEXT CHECK (quota_window IS NULL OR quota_window IN ('five_hour', 'weekly')),
  PRIMARY KEY (agent_id, at)
) STRICT, WITHOUT ROWID;

-- What a team task said about its work (TeamWork as JSON) and where it went and why
-- (TeamPlacement as JSON). Kept apart from team_jobs, which is saved with INSERT OR REPLACE;
-- deleting a task deletes its row.
CREATE TABLE team_job_dispatch (
  job_id TEXT PRIMARY KEY,
  work TEXT CHECK (work IS NULL OR length(CAST(work AS BLOB)) <= 8192),
  placement TEXT CHECK (placement IS NULL OR length(CAST(placement AS BLOB)) <= 8192),
  updated_at INTEGER NOT NULL
) STRICT, WITHOUT ROWID;

-- Suggestion cards (TeamSuggestion as JSON); the state and when it was decided are columns,
-- and what the body says about them is ignored.
CREATE TABLE team_suggestions (
  id TEXT PRIMARY KEY CHECK (length(id) = 6 AND substr(id, 1, 1) = 's'),
  team_id TEXT NOT NULL REFERENCES teams(id) ON DELETE CASCADE,
  goal_id TEXT,
  body TEXT NOT NULL CHECK (length(CAST(body AS BLOB)) <= 16384),
  state TEXT NOT NULL CHECK (state IN ('open', 'applied', 'dismissed', 'obsolete')),
  created_at INTEGER NOT NULL,
  decided_at INTEGER
) STRICT;
CREATE INDEX team_suggestions_team ON team_suggestions(team_id, created_at);

-- Risks: `low` and `medium` join `high`; `normal` (not stated) is no row.
CREATE TABLE team_job_risks_v2 (
  job_id TEXT PRIMARY KEY,
  risk TEXT NOT NULL CHECK (risk IN ('low', 'medium', 'high'))
) STRICT;
INSERT INTO team_job_risks_v2 (job_id, risk) SELECT job_id, risk FROM team_job_risks;
DROP TABLE team_job_risks;
ALTER TABLE team_job_risks_v2 RENAME TO team_job_risks;
