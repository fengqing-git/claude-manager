-- Work orders (docs/delegation.md〈工單〉): tasks queue per main account with a number, a
-- priority, who may do them and what they wait for; the daemon's scheduler starts them. A
-- finished run waits for review; every run and review is kept in team_job_history.

-- The factory switch (開工／暫停) and the next task number of each main account.
ALTER TABLE team_settings
  ADD COLUMN factory_running INTEGER NOT NULL DEFAULT 1 CHECK (factory_running IN (0, 1));
ALTER TABLE team_settings ADD COLUMN next_number INTEGER NOT NULL DEFAULT 1;

-- New states (waiting_answer: its worker asked the main account something), and a task that
-- waits for its first start has no worker, branch or worktree yet.
CREATE TABLE team_jobs_v3 (
  id TEXT PRIMARY KEY,
  leader_id TEXT NOT NULL REFERENCES instances(id) ON DELETE CASCADE,
  helper_id TEXT REFERENCES instances(id) ON DELETE CASCADE,
  agent_id TEXT,
  helper_name TEXT NOT NULL DEFAULT '',
  title TEXT NOT NULL,
  state TEXT NOT NULL CHECK (state IN
    ('queued', 'starting', 'working', 'pausing', 'paused', 'review', 'changes_requested',
     'waiting_answer', 'done', 'failed', 'cancelled')),
  branch TEXT NOT NULL DEFAULT '',
  worktree TEXT NOT NULL DEFAULT '',
  -- The commit the branch started from; empty before the first start.
  base TEXT NOT NULL DEFAULT '',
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
  parent_conversation TEXT,
  -- Sequential per main account, shown as T-0001.
  number INTEGER NOT NULL CHECK (number >= 1),
  priority TEXT NOT NULL DEFAULT 'normal' CHECK (priority IN ('urgent', 'high', 'normal', 'low')),
  -- Queue order within a priority, lowest first.
  rank INTEGER NOT NULL,
  -- Who may do it (JSON {accounts, agents, kinds}); '{}' is anyone.
  eligibility TEXT NOT NULL DEFAULT '{}',
  -- Task ids that must be accepted first (JSON array).
  depends_on TEXT NOT NULL DEFAULT '[]',
  -- The repository folder on this computer, and the main account's working folder there that
  -- handed it out (its conversation's folder).
  folder TEXT NOT NULL DEFAULT '',
  origin_cwd TEXT,
  -- What a task that has not started yet starts from (a commit, branch or tag).
  base_ref TEXT,
  -- The task as handed out, and how it will be judged.
  spec TEXT,
  criteria TEXT,
  -- How many times it was sent back.
  round INTEGER NOT NULL DEFAULT 0,
  CHECK (helper_id IS NULL OR agent_id IS NULL)
) STRICT;

INSERT INTO team_jobs_v3 (
  id, leader_id, helper_id, agent_id, helper_name, title, state, branch, worktree, base,
  session_id, model, effort, summary, note, changed_files, timeout_minutes, worked_seconds,
  outcome, pending_message, task, cleaned, run_started_at, run_ended_at, created_at,
  updated_at, parent_conversation, number, rank, spec
)
SELECT
  id, leader_id, helper_id, agent_id, helper_name, title, state, branch, worktree, base,
  session_id, model, effort, summary, note, changed_files, timeout_minutes, worked_seconds,
  outcome, pending_message, task, cleaned, run_started_at, run_ended_at, created_at,
  updated_at, parent_conversation,
  ROW_NUMBER() OVER (PARTITION BY leader_id ORDER BY created_at, id),
  created_at * 1024,
  task
FROM team_jobs;

DROP TABLE team_jobs;
ALTER TABLE team_jobs_v3 RENAME TO team_jobs;
CREATE INDEX team_jobs_leader ON team_jobs(leader_id, updated_at);
CREATE INDEX team_jobs_helper ON team_jobs(helper_id);
CREATE INDEX team_jobs_agent ON team_jobs(agent_id);
-- Not unique: tasks are saved with INSERT OR REPLACE, which would delete a task whose number
-- another one took. Numbers come from team_settings.next_number.
CREATE INDEX team_jobs_number ON team_jobs(leader_id, number);

UPDATE team_settings SET next_number = 1 + COALESCE(
  (SELECT MAX(number) FROM team_jobs WHERE team_jobs.leader_id = team_settings.instance_id), 0);

-- Every round of a task, appended and never changed: created, each run (attempt), each review,
-- reassignment. The body is the entry as JSON. No foreign key to team_jobs, which is saved
-- with INSERT OR REPLACE; deleting a task deletes its history explicitly.
CREATE TABLE team_job_history (
  id INTEGER PRIMARY KEY,
  job_id TEXT NOT NULL,
  kind TEXT NOT NULL CHECK (kind IN
    ('created', 'attempt', 'review', 'reassigned', 'question', 'answer')),
  body TEXT NOT NULL,
  created_at INTEGER NOT NULL
) STRICT;
CREATE INDEX team_job_history_job ON team_job_history(job_id, id);
