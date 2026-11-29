-- Agents on this computer that main accounts may hand tasks to (docs/delegation.md
-- 〈這台電腦上的 agent〉). The program and its fixed arguments are the user's; a task only
-- adds text on stdin.
CREATE TABLE host_agents (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL COLLATE NOCASE UNIQUE,
  kind TEXT NOT NULL CHECK (kind IN ('codex', 'claude_code', 'gemini', 'custom')),
  -- An absolute path on this computer.
  program TEXT NOT NULL,
  -- Fixed arguments as a JSON array of strings; only custom agents have any.
  args TEXT NOT NULL DEFAULT '[]',
  model TEXT,
  concurrency INTEGER NOT NULL CHECK (concurrency BETWEEN 1 AND 4),
  -- What `--version` printed when it was last checked.
  version TEXT,
  created_at INTEGER NOT NULL
) STRICT;

-- The agents each main account may hand tasks to, in the order the user listed them.
CREATE TABLE team_agents (
  instance_id TEXT NOT NULL REFERENCES team_settings(instance_id) ON DELETE CASCADE,
  agent_id TEXT NOT NULL REFERENCES host_agents(id) ON DELETE CASCADE,
  position INTEGER NOT NULL,
  PRIMARY KEY (instance_id, agent_id)
) STRICT, WITHOUT ROWID;
CREATE INDEX team_agents_agent ON team_agents(agent_id);

-- A task is done by an account (helper_id) or by an agent (agent_id), never both. Tasks
-- outlive a removed agent, so agent_id has no reference; helper_name keeps the name either
-- had when the task started. task is kept only for custom agents, which have no conversation
-- to continue: a follow-up runs the task again.
CREATE TABLE team_jobs_v2 (
  id TEXT PRIMARY KEY,
  leader_id TEXT NOT NULL REFERENCES instances(id) ON DELETE CASCADE,
  helper_id TEXT REFERENCES instances(id) ON DELETE CASCADE,
  agent_id TEXT,
  helper_name TEXT NOT NULL DEFAULT '',
  title TEXT NOT NULL,
  state TEXT NOT NULL CHECK (state IN
    ('starting', 'working', 'pausing', 'paused', 'done', 'failed', 'cancelled')),
  branch TEXT NOT NULL,
  worktree TEXT NOT NULL,
  base TEXT NOT NULL,
  session_id TEXT,
  model TEXT,
  effort TEXT,
  summary TEXT,
  note TEXT,
  changed_files INTEGER,
  timeout_minutes INTEGER NOT NULL CHECK (timeout_minutes >= 1),
  worked_seconds INTEGER NOT NULL DEFAULT 0,
  outcome TEXT,
  pending_message TEXT,
  task TEXT,
  cleaned INTEGER NOT NULL DEFAULT 0 CHECK (cleaned IN (0, 1)),
  run_started_at INTEGER,
  run_ended_at INTEGER,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL,
  CHECK ((helper_id IS NULL) <> (agent_id IS NULL))
) STRICT;

INSERT INTO team_jobs_v2 (
  id, leader_id, helper_id, agent_id, helper_name, title, state, branch, worktree, base,
  session_id, model, effort, summary, note, changed_files, timeout_minutes, worked_seconds,
  outcome, pending_message, task, cleaned, run_started_at, run_ended_at, created_at,
  updated_at
)
SELECT
  id, leader_id, helper_id, NULL,
  COALESCE((SELECT name FROM instances WHERE instances.id = team_jobs.helper_id), ''),
  title, state, branch, worktree, base, session_id, model, effort, summary, note,
  changed_files, timeout_minutes, worked_seconds, outcome, pending_message, NULL, cleaned,
  run_started_at, run_ended_at, created_at, updated_at
FROM team_jobs;

DROP TABLE team_jobs;
ALTER TABLE team_jobs_v2 RENAME TO team_jobs;
CREATE INDEX team_jobs_leader ON team_jobs(leader_id, updated_at);
CREATE INDEX team_jobs_helper ON team_jobs(helper_id);
CREATE INDEX team_jobs_agent ON team_jobs(agent_id);
