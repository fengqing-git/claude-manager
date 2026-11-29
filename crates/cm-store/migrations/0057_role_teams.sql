-- Role-based teams (docs/role-teams.md): teams with roles, each role with its members (accounts
-- or agents on this computer), each assignment with its own concurrency. Every account that
-- had collaboration turned on, or has tasks of its own, becomes a team of its own here; its old
-- tasks are kept as read-only records of that team. team_settings, team_helpers, team_agents
-- and team_projects stay as they are: old tasks still under way finish under the old rules.

CREATE TABLE teams (
  id TEXT PRIMARY KEY CHECK (length(id) = 6 AND substr(id, 1, 1) = 'g'),
  -- NULL only for a team made here from an account's collaboration and not renamed since: it
  -- is called after from_account.
  name TEXT CHECK (name IS NULL OR length(name) >= 1),
  from_account TEXT REFERENCES instances(id) ON DELETE SET NULL,
  -- The project folders, a JSON array of paths on this computer.
  folders TEXT NOT NULL DEFAULT '[]',
  five_hour_switches INTEGER NOT NULL DEFAULT 0 CHECK (five_hour_switches IN (0, 1)),
  failures_switch INTEGER NOT NULL DEFAULT 1 CHECK (failures_switch IN (0, 1)),
  failures_before_switch INTEGER NOT NULL DEFAULT 3
    CHECK (failures_before_switch BETWEEN 1 AND 10),
  factory_running INTEGER NOT NULL DEFAULT 1 CHECK (factory_running IN (0, 1)),
  next_number INTEGER NOT NULL DEFAULT 1 CHECK (next_number >= 1),
  -- How often 監工 is woken for review, moved here from team_settings (owner, 2026-11-27).
  check_rounds INTEGER NOT NULL DEFAULT 3 CHECK (check_rounds BETWEEN 1 AND 10),
  digest_minutes INTEGER NOT NULL DEFAULT 30 CHECK (digest_minutes BETWEEN 0 AND 1440),
  digest_tasks INTEGER NOT NULL DEFAULT 5 CHECK (digest_tasks BETWEEN 1 AND 100),
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
) STRICT;

-- A preset role's id is its preset (`coding`); a role the person added has `r` and five
-- characters. NULL name or duty is the preset's own. Every team has `lead`, first.
CREATE TABLE team_roles (
  team_id TEXT NOT NULL REFERENCES teams(id) ON DELETE CASCADE,
  id TEXT NOT NULL CHECK (length(id) BETWEEN 1 AND 32),
  preset TEXT CHECK (preset IS NULL OR preset = id),
  name TEXT,
  duty TEXT,
  -- A TeamRoleAvatar as JSON.
  avatar TEXT NOT NULL,
  model TEXT,
  effort TEXT,
  -- NULL follows the team.
  five_hour_switches INTEGER CHECK (five_hour_switches IN (0, 1)),
  failures_switch INTEGER CHECK (failures_switch IN (0, 1)),
  position INTEGER NOT NULL,
  PRIMARY KEY (team_id, id),
  CHECK (preset IS NOT NULL OR (name IS NOT NULL AND duty IS NOT NULL))
) STRICT, WITHOUT ROWID;

-- One row per assignment: an account or an agent in one role of one team, with its own
-- concurrency, in switching order.
CREATE TABLE team_members (
  team_id TEXT NOT NULL,
  role_id TEXT NOT NULL,
  instance_id TEXT REFERENCES instances(id) ON DELETE CASCADE,
  agent_id TEXT REFERENCES host_agents(id) ON DELETE CASCADE,
  concurrency INTEGER NOT NULL CHECK (concurrency BETWEEN 1 AND 1024),
  position INTEGER NOT NULL,
  FOREIGN KEY (team_id, role_id) REFERENCES team_roles(team_id, id) ON DELETE CASCADE,
  CHECK ((instance_id IS NULL) <> (agent_id IS NULL))
) STRICT;
CREATE UNIQUE INDEX team_members_account ON team_members(team_id, role_id, instance_id)
  WHERE instance_id IS NOT NULL;
CREATE UNIQUE INDEX team_members_agent ON team_members(team_id, role_id, agent_id)
  WHERE agent_id IS NOT NULL;
CREATE INDEX team_members_instance ON team_members(instance_id);
CREATE INDEX team_members_agent_id ON team_members(agent_id);

-- 團隊記憶: never secrets (the daemon refuses lines that look like one).
CREATE TABLE team_memory (
  team_id TEXT PRIMARY KEY REFERENCES teams(id) ON DELETE CASCADE,
  text TEXT NOT NULL CHECK (length(CAST(text AS BLOB)) <= 32768),
  revision INTEGER NOT NULL CHECK (revision >= 1),
  updated_at INTEGER NOT NULL,
  updated_by TEXT NOT NULL CHECK (updated_by IN ('user', 'lead'))
) STRICT, WITHOUT ROWID;

-- Each goal is one 監工 main conversation.
CREATE TABLE team_goals (
  id TEXT PRIMARY KEY CHECK (length(id) = 6 AND substr(id, 1, 1) = 'o'),
  team_id TEXT NOT NULL REFERENCES teams(id) ON DELETE CASCADE,
  title TEXT NOT NULL,
  folder TEXT NOT NULL,
  session TEXT,
  -- The 監工 member that runs it now (or last did).
  lead_instance TEXT REFERENCES instances(id) ON DELETE SET NULL,
  state TEXT NOT NULL CHECK (state IN ('starting', 'running', 'idle', 'waiting_lead')),
  is_archived INTEGER NOT NULL DEFAULT 0 CHECK (is_archived IN (0, 1)),
  -- The latest TeamLeadChange entries as a JSON array, at most 20.
  lead_changes TEXT NOT NULL DEFAULT '[]',
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
) STRICT;
CREATE INDEX team_goals_team ON team_goals(team_id, created_at);

-- A task's handoff pack (TeamHandoff as JSON). No foreign key to team_jobs, which is saved with
-- INSERT OR REPLACE; deleting a task deletes its pack explicitly.
CREATE TABLE team_handoffs (
  job_id TEXT PRIMARY KEY,
  body TEXT NOT NULL CHECK (length(CAST(body AS BLOB)) <= 65536),
  revision INTEGER NOT NULL CHECK (revision >= 0),
  updated_at INTEGER NOT NULL
) STRICT, WITHOUT ROWID;

-- A team's activity feed (TeamActivity as JSON without seq and at); the newest 2,000 stay.
CREATE TABLE team_activity (
  team_id TEXT NOT NULL REFERENCES teams(id) ON DELETE CASCADE,
  seq INTEGER NOT NULL CHECK (seq >= 1),
  at INTEGER NOT NULL,
  body TEXT NOT NULL,
  PRIMARY KEY (team_id, seq)
) STRICT, WITHOUT ROWID;

-- Members the person paused (暫停這位成員), in every team: `account:<uuid>` or `agent:<id>`.
CREATE TABLE team_worker_holds (
  worker TEXT PRIMARY KEY CHECK (worker LIKE 'account:%' OR worker LIKE 'agent:%'),
  held_at INTEGER NOT NULL
) STRICT, WITHOUT ROWID;

-- Each project (repository folder) of a team: its check command (驗收指令), moved here from
-- team_projects (owner, 2026-11-27).
CREATE TABLE team_checks (
  team_id TEXT NOT NULL REFERENCES teams(id) ON DELETE CASCADE,
  folder TEXT NOT NULL,
  check_command TEXT,
  check_timeout_minutes INTEGER NOT NULL DEFAULT 10
    CHECK (check_timeout_minutes BETWEEN 1 AND 120),
  PRIMARY KEY (team_id, folder)
) STRICT, WITHOUT ROWID;

-- Tasks belong to a team now: a deleted account no longer takes them along (old tasks are
-- deleted with their account explicitly), so leader_id and helper_id lose their references
-- like agent_id. leader_id names the 監工 that handed a team task out, for display.
CREATE TABLE team_jobs_v4 (
  id TEXT PRIMARY KEY,
  leader_id TEXT NOT NULL,
  helper_id TEXT,
  agent_id TEXT,
  helper_name TEXT NOT NULL DEFAULT '',
  title TEXT NOT NULL,
  state TEXT NOT NULL CHECK (state IN
    ('queued', 'starting', 'working', 'pausing', 'paused', 'review', 'changes_requested',
     'waiting_answer', 'done', 'failed', 'cancelled')),
  branch TEXT NOT NULL DEFAULT '',
  worktree TEXT NOT NULL DEFAULT '',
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
  number INTEGER NOT NULL CHECK (number >= 1),
  priority TEXT NOT NULL DEFAULT 'normal' CHECK (priority IN ('urgent', 'high', 'normal', 'low')),
  rank INTEGER NOT NULL,
  eligibility TEXT NOT NULL DEFAULT '{}',
  depends_on TEXT NOT NULL DEFAULT '[]',
  folder TEXT NOT NULL DEFAULT '',
  origin_cwd TEXT,
  base_ref TEXT,
  spec TEXT,
  criteria TEXT,
  round INTEGER NOT NULL DEFAULT 0,
  avoid_worker TEXT,
  parent_desktop INTEGER NOT NULL DEFAULT 0 CHECK (parent_desktop IN (0, 1)),
  team_id TEXT REFERENCES teams(id) ON DELETE CASCADE,
  -- NULL for an old task.
  role_id TEXT,
  goal_id TEXT,
  is_legacy INTEGER NOT NULL DEFAULT 0 CHECK (is_legacy IN (0, 1)),
  -- How many times it changed members.
  handovers INTEGER NOT NULL DEFAULT 0 CHECK (handovers >= 0),
  CHECK (helper_id IS NULL OR agent_id IS NULL)
) STRICT;

INSERT INTO team_jobs_v4 (
  id, leader_id, helper_id, agent_id, helper_name, title, state, branch, worktree, base,
  session_id, model, effort, summary, note, changed_files, timeout_minutes, worked_seconds,
  outcome, pending_message, task, cleaned, run_started_at, run_ended_at, created_at,
  updated_at, parent_conversation, number, priority, rank, eligibility, depends_on, folder,
  origin_cwd, base_ref, spec, criteria, round, avoid_worker, parent_desktop
)
SELECT
  id, leader_id, helper_id, agent_id, helper_name, title, state, branch, worktree, base,
  session_id, model, effort, summary, note, changed_files, timeout_minutes, worked_seconds,
  outcome, pending_message, task, cleaned, run_started_at, run_ended_at, created_at,
  updated_at, parent_conversation, number, priority, rank, eligibility, depends_on, folder,
  origin_cwd, base_ref, spec, criteria, round, avoid_worker, parent_desktop
FROM team_jobs;

DROP TABLE team_jobs;
ALTER TABLE team_jobs_v4 RENAME TO team_jobs;
CREATE INDEX team_jobs_leader ON team_jobs(leader_id, updated_at);
CREATE INDEX team_jobs_helper ON team_jobs(helper_id);
CREATE INDEX team_jobs_agent ON team_jobs(agent_id);
CREATE INDEX team_jobs_number ON team_jobs(leader_id, number);
CREATE INDEX team_jobs_team ON team_jobs(team_id, role_id);

-- A team for every account that had collaboration on, or tasks it handed out. Ids are `g`
-- and the account's place in the account list. Collaboration turned off: the team holds its
-- old records and its members, nothing else of its settings.
INSERT INTO teams (
  id, name, from_account, folders, factory_running, next_number, check_rounds,
  digest_minutes, digest_tasks, created_at, updated_at
)
SELECT
  'g' || printf('%05d', ROW_NUMBER() OVER (ORDER BY instances.sort_order, instances.slot)),
  NULL,
  instances.id,
  '[]',
  CASE WHEN team_settings.enabled = 1 THEN team_settings.factory_running ELSE 1 END,
  max(
    COALESCE(team_settings.next_number, 1),
    1 + COALESCE(
      (SELECT MAX(number) FROM team_jobs WHERE team_jobs.leader_id = instances.id), 0)
  ),
  CASE WHEN team_settings.enabled = 1 THEN team_settings.check_rounds ELSE 3 END,
  CASE WHEN team_settings.enabled = 1 THEN team_settings.digest_minutes ELSE 30 END,
  CASE WHEN team_settings.enabled = 1 THEN team_settings.digest_tasks ELSE 5 END,
  CAST((julianday('now') - 2440587.5) * 86400000 AS INTEGER),
  CAST((julianday('now') - 2440587.5) * 86400000 AS INTEGER)
FROM instances
LEFT JOIN team_settings ON team_settings.instance_id = instances.id
WHERE team_settings.enabled = 1
  OR EXISTS (SELECT 1 FROM team_jobs WHERE team_jobs.leader_id = instances.id);

-- The twelve preset roles, with TeamRolePreset::default_avatar.
WITH presets (id, position, avatar) AS (VALUES
  ('lead', 0, '{"kind":"icon","icon":"lead","color":"amber"}'),
  ('research', 1, '{"kind":"icon","icon":"research","color":"teal"}'),
  ('product', 2, '{"kind":"icon","icon":"product","color":"violet"}'),
  ('architecture', 3, '{"kind":"icon","icon":"architecture","color":"indigo"}'),
  ('ui_design', 4, '{"kind":"icon","icon":"design","color":"pink"}'),
  ('coding', 5, '{"kind":"icon","icon":"code","color":"blue"}'),
  ('code_review', 6, '{"kind":"icon","icon":"review","color":"orange"}'),
  ('testing', 7, '{"kind":"icon","icon":"test","color":"green"}'),
  ('debugging', 8, '{"kind":"icon","icon":"debug","color":"red"}'),
  ('acceptance', 9, '{"kind":"icon","icon":"acceptance","color":"teal"}'),
  ('operations', 10, '{"kind":"icon","icon":"operations","color":"slate"}'),
  ('docs', 11, '{"kind":"icon","icon":"docs","color":"violet"}')
)
INSERT INTO team_roles (team_id, id, preset, avatar, position)
SELECT teams.id, presets.id, presets.id, presets.avatar, presets.position
FROM teams, presets;

-- 監工: the account itself, two main conversations at once.
INSERT INTO team_members (team_id, role_id, instance_id, agent_id, concurrency, position)
SELECT id, 'lead', from_account, NULL, 2, 0 FROM teams;

-- 程式設計: its helpers in their order (as many tasks as the account's task limit, else two,
-- as the old capacity counted), then its agents (their own concurrency).
INSERT INTO team_members (team_id, role_id, instance_id, agent_id, concurrency, position)
SELECT team_id, 'coding', instance_id, agent_id, concurrency,
  ROW_NUMBER() OVER (PARTITION BY team_id ORDER BY kind, position) - 1
FROM (
  SELECT teams.id AS team_id, team_helpers.helper_id AS instance_id, NULL AS agent_id,
    COALESCE(instances.task_limit, 2) AS concurrency, 0 AS kind,
    team_helpers.position AS position
  FROM teams
  JOIN team_helpers ON team_helpers.instance_id = teams.from_account
  JOIN instances ON instances.id = team_helpers.helper_id
  UNION ALL
  SELECT teams.id, NULL, team_agents.agent_id, min(max(host_agents.concurrency, 1), 1024), 1,
    team_agents.position
  FROM teams
  JOIN team_agents ON team_agents.instance_id = teams.from_account
  JOIN host_agents ON host_agents.id = team_agents.agent_id
);

-- Check commands, for the teams of accounts that had collaboration on.
INSERT INTO team_checks (team_id, folder, check_command, check_timeout_minutes)
SELECT teams.id, team_projects.folder, team_projects.check_command,
  team_projects.check_timeout_minutes
FROM team_projects
JOIN teams ON teams.from_account = team_projects.leader_id
JOIN team_settings ON team_settings.instance_id = team_projects.leader_id
WHERE team_settings.enabled = 1;

-- Every task so far is an old record of its main account's team.
UPDATE team_jobs SET
  team_id = (SELECT teams.id FROM teams WHERE teams.from_account = team_jobs.leader_id),
  is_legacy = 1;
