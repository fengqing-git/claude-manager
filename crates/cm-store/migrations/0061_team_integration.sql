-- Automatic dispatch in role-based teams, phase 2 (docs/team-dispatch.md〈第 2 階段〉): each
-- goal's integration branch and merge queue, each project's list of checks, and what a team task
-- carries of its cross review, escalation and integration. Nothing reads them until the
-- scheduler does; every default keeps today's behaviour.

-- One goal's integration branch (cm/goal/<goal>) in one repository. Bodies are JSON the daemon
-- writes and checks.
CREATE TABLE team_integrations (
  goal_id TEXT NOT NULL REFERENCES team_goals(id) ON DELETE CASCADE,
  repository TEXT NOT NULL CHECK (length(CAST(repository AS BLOB)) BETWEEN 1 AND 4096),
  team_id TEXT NOT NULL REFERENCES teams(id) ON DELETE CASCADE,
  branch TEXT NOT NULL CHECK (branch = 'cm/goal/' || goal_id),
  base TEXT NOT NULL CHECK (length(base) IN (40, 64)),
  head TEXT CHECK (head IS NULL OR length(head) IN (40, 64)),
  work_branch TEXT CHECK (work_branch IS NULL OR length(CAST(work_branch AS BLOB)) <= 255),
  synced TEXT CHECK (synced IS NULL OR length(synced) IN (40, 64)),
  worktree TEXT CHECK (worktree IS NULL OR length(CAST(worktree AS BLOB)) <= 4096),
  state TEXT NOT NULL DEFAULT 'idle' CHECK (state IN
    ('idle', 'merging', 'checking', 'conflict', 'passed', 'failed', 'landed')),
  problem TEXT CHECK (problem IS NULL OR problem IN
    ('no_git_account', 'worktree_failed', 'sync_conflict', 'git_failed')),
  note TEXT CHECK (note IS NULL OR length(note) <= 500),
  -- TeamIntegrationCheck as JSON.
  last_check TEXT CHECK (last_check IS NULL OR length(CAST(last_check AS BLOB)) <= 65536),
  final_rounds INTEGER NOT NULL DEFAULT 0 CHECK (final_rounds BETWEEN 0 AND 3),
  -- TeamLanding as JSON.
  landed TEXT CHECK (landed IS NULL OR length(CAST(landed AS BLOB)) <= 4096),
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL,
  PRIMARY KEY (goal_id, repository)
) STRICT, WITHOUT ROWID;
CREATE INDEX team_integrations_team ON team_integrations(team_id, created_at);

-- Accepted tasks in their goal's merge queue, one row a task. No foreign key to team_jobs,
-- which is saved with INSERT OR REPLACE; deleting a task deletes its row.
CREATE TABLE team_merge_queue (
  job_id TEXT PRIMARY KEY,
  goal_id TEXT NOT NULL,
  repository TEXT NOT NULL,
  state TEXT NOT NULL CHECK (state IN
    ('queued', 'merging', 'checking', 'merged', 'conflict', 'check_failed', 'failed')),
  task_commit TEXT NOT NULL CHECK (length(task_commit) IN (40, 64)),
  queued_at INTEGER NOT NULL,
  at INTEGER NOT NULL,
  -- A JSON array of file names.
  conflict_files TEXT CHECK (conflict_files IS NULL OR length(CAST(conflict_files AS BLOB)) <= 32768),
  integration_job TEXT,
  rounds INTEGER NOT NULL DEFAULT 0 CHECK (rounds BETWEEN 0 AND 3),
  merge_commit TEXT CHECK (merge_commit IS NULL OR length(merge_commit) IN (40, 64)),
  note TEXT CHECK (note IS NULL OR length(note) <= 500),
  FOREIGN KEY (goal_id, repository) REFERENCES team_integrations(goal_id, repository)
    ON DELETE CASCADE
) STRICT;
CREATE INDEX team_merge_queue_integration ON team_merge_queue(goal_id, repository, queued_at);

-- Each project's list of checks (驗收清單), written only by the person. The old check command
-- of each project becomes the check 'default' that runs after each task's report; team_checks
-- stays for older daemons' sake and is kept in step with it.
CREATE TABLE team_check_defs (
  team_id TEXT NOT NULL REFERENCES teams(id) ON DELETE CASCADE,
  folder TEXT NOT NULL,
  id TEXT NOT NULL CHECK (length(id) BETWEEN 1 AND 32 AND id NOT GLOB '*[^a-z0-9_-]*'),
  name TEXT CHECK (name IS NULL OR length(name) BETWEEN 1 AND 80),
  command TEXT NOT NULL CHECK (length(CAST(command AS BLOB)) BETWEEN 1 AND 4096),
  timeout_minutes INTEGER NOT NULL DEFAULT 10 CHECK (timeout_minutes BETWEEN 1 AND 120),
  platform TEXT CHECK (platform IS NULL OR platform IN ('linux', 'mac', 'windows')),
  on_task INTEGER NOT NULL DEFAULT 1 CHECK (on_task IN (0, 1)),
  on_merge INTEGER NOT NULL DEFAULT 0 CHECK (on_merge IN (0, 1)),
  on_final INTEGER NOT NULL DEFAULT 0 CHECK (on_final IN (0, 1)),
  position INTEGER NOT NULL,
  CHECK (on_task + on_merge + on_final >= 1),
  PRIMARY KEY (team_id, folder, id)
) STRICT, WITHOUT ROWID;
INSERT INTO team_check_defs (team_id, folder, id, command, timeout_minutes, position)
  SELECT team_id, folder, 'default', trim(check_command), check_timeout_minutes, 0
  FROM team_checks
  WHERE check_command IS NOT NULL
    AND length(CAST(trim(check_command) AS BLOB)) BETWEEN 1 AND 4096;

-- What a team task carries of phase 2 besides its merge: its cross review (TeamReviewLink),
-- what it reviews (TeamReviewTarget), its escalation (TeamEscalation) and what it integrates
-- (TeamIntegrates), each JSON. Kept apart from team_job_dispatch so that phase 1's writes of
-- work and placement never touch them; deleting a task deletes its row.
CREATE TABLE team_job_links (
  job_id TEXT PRIMARY KEY,
  review TEXT CHECK (review IS NULL OR length(CAST(review AS BLOB)) <= 8192),
  reviews TEXT CHECK (reviews IS NULL OR length(CAST(reviews AS BLOB)) <= 8192),
  escalation TEXT CHECK (escalation IS NULL OR length(CAST(escalation AS BLOB)) <= 8192),
  integrates TEXT CHECK (integrates IS NULL OR length(CAST(integrates AS BLOB)) <= 8192),
  updated_at INTEGER NOT NULL,
  CHECK (review IS NOT NULL OR reviews IS NOT NULL OR escalation IS NOT NULL
    OR integrates IS NOT NULL)
) STRICT, WITHOUT ROWID;

-- History may hold `cross_review`, `escalated` and `merge` entries. SQLite cannot change a CHECK,
-- so the table is copied into a new one; nothing refers to it.
CREATE TABLE team_job_history_v4 (
  id INTEGER PRIMARY KEY,
  job_id TEXT NOT NULL,
  kind TEXT NOT NULL CHECK (kind IN
    ('created', 'attempt', 'review', 'reassigned', 'question', 'answer', 'check', 'retry',
     'cancelled', 'cross_review', 'escalated', 'merge')),
  body TEXT NOT NULL,
  created_at INTEGER NOT NULL
) STRICT;
INSERT INTO team_job_history_v4 (id, job_id, kind, body, created_at)
  SELECT id, job_id, kind, body, created_at FROM team_job_history;
DROP TABLE team_job_history;
ALTER TABLE team_job_history_v4 RENAME TO team_job_history;
CREATE INDEX team_job_history_job ON team_job_history(job_id, id);

-- Notifications may be of kind `integration`: news of a goal's integration branch for 監工.
CREATE TABLE team_notifications_v3 (
  id INTEGER PRIMARY KEY,
  job_id TEXT NOT NULL,
  leader_id TEXT NOT NULL REFERENCES instances(id) ON DELETE CASCADE,
  kind TEXT NOT NULL CHECK (
    kind IN ('finished', 'failed', 'paused', 'cancelled', 'message', 'user_message',
             'integration')
  ),
  text TEXT NOT NULL,
  created_at INTEGER NOT NULL
) STRICT;
INSERT INTO team_notifications_v3 (id, job_id, leader_id, kind, text, created_at)
  SELECT id, job_id, leader_id, kind, text, created_at FROM team_notifications;
DROP TABLE team_notifications;
ALTER TABLE team_notifications_v3 RENAME TO team_notifications;
CREATE INDEX team_notifications_job ON team_notifications(job_id);
