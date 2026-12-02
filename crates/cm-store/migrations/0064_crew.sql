-- 協作 rewritten (docs/crew.md): projects with member cards, goals (one 監工 conversation each),
-- and tasks, each one member's conversation. The old teams' tables stay as they are; the daemon
-- converts them once (crew_meta 'converted_at') and never reads them for work again.

CREATE TABLE crew_projects (
  id TEXT PRIMARY KEY CHECK (length(id) = 6 AND substr(id, 1, 1) = 'g'),
  name TEXT CHECK (name IS NULL OR length(name) BETWEEN 1 AND 256),
  from_account TEXT REFERENCES instances(id) ON DELETE SET NULL,
  -- JSON arrays: paths on this computer, and CrewCapacity.
  folders TEXT NOT NULL DEFAULT '[]',
  capacities TEXT NOT NULL DEFAULT '[]',
  ask_before_landing INTEGER NOT NULL DEFAULT 0 CHECK (ask_before_landing IN (0, 1)),
  handbook TEXT NOT NULL DEFAULT '' CHECK (length(CAST(handbook AS BLOB)) <= 32768),
  handbook_at INTEGER,
  handbook_by TEXT CHECK (handbook_by IS NULL OR handbook_by IN ('user', 'lead')),
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
) STRICT;

CREATE TABLE crew_members (
  id TEXT PRIMARY KEY CHECK (length(id) = 6 AND substr(id, 1, 1) = 'm'),
  project_id TEXT NOT NULL REFERENCES crew_projects(id) ON DELETE CASCADE,
  name TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 64),
  -- A TeamRoleAvatar as JSON.
  avatar TEXT NOT NULL,
  instance_id TEXT REFERENCES instances(id) ON DELETE CASCADE,
  agent_id TEXT REFERENCES host_agents(id) ON DELETE CASCADE,
  is_lead INTEGER NOT NULL DEFAULT 0 CHECK (is_lead IN (0, 1)),
  model TEXT CHECK (model IS NULL OR length(model) BETWEEN 1 AND 128),
  effort TEXT CHECK (effort IS NULL OR length(effort) BETWEEN 1 AND 32),
  tier TEXT CHECK (tier IS NULL OR length(tier) BETWEEN 1 AND 32),
  seats INTEGER NOT NULL DEFAULT 1 CHECK (seats BETWEEN 1 AND 256),
  note TEXT CHECK (note IS NULL OR length(note) <= 800),
  is_held INTEGER NOT NULL DEFAULT 0 CHECK (is_held IN (0, 1)),
  position INTEGER NOT NULL,
  CHECK ((instance_id IS NULL) <> (agent_id IS NULL)),
  CHECK (is_lead = 0 OR instance_id IS NOT NULL)
) STRICT;
CREATE INDEX crew_members_project ON crew_members(project_id, position);
CREATE INDEX crew_members_instance ON crew_members(instance_id);
CREATE INDEX crew_members_agent ON crew_members(agent_id);

CREATE TABLE crew_goals (
  id TEXT PRIMARY KEY CHECK (length(id) = 6 AND substr(id, 1, 1) = 'o'),
  project_id TEXT NOT NULL REFERENCES crew_projects(id) ON DELETE CASCADE,
  title TEXT NOT NULL,
  folder TEXT NOT NULL,
  session TEXT,
  lead_instance TEXT REFERENCES instances(id) ON DELETE SET NULL,
  state TEXT NOT NULL CHECK (state IN ('starting', 'running', 'idle', 'waiting')),
  -- The latest TeamLeadChange entries as a JSON array, at most 20.
  lead_changes TEXT NOT NULL DEFAULT '[]',
  -- Its git: the repository, its branch, the branch work lands on, its worktree.
  repository TEXT,
  branch TEXT CHECK (branch IS NULL OR branch = 'cm/goal/' || id),
  base TEXT CHECK (base IS NULL OR length(base) IN (40, 64)),
  work_branch TEXT CHECK (work_branch IS NULL OR length(CAST(work_branch AS BLOB)) <= 255),
  worktree TEXT,
  -- CrewLanding as JSON.
  landing TEXT CHECK (landing IS NULL OR length(CAST(landing AS BLOB)) <= 16384),
  is_archived INTEGER NOT NULL DEFAULT 0 CHECK (is_archived IN (0, 1)),
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
) STRICT;
CREATE INDEX crew_goals_project ON crew_goals(project_id, created_at);

-- What lists show of a task; its spec and report are apart (crew_task_texts), so that lists of
-- hundreds never read them.
CREATE TABLE crew_tasks (
  seq INTEGER PRIMARY KEY AUTOINCREMENT,
  id TEXT NOT NULL UNIQUE CHECK (length(id) BETWEEN 4 AND 6),
  goal_id TEXT NOT NULL REFERENCES crew_goals(id) ON DELETE CASCADE,
  project_id TEXT NOT NULL,
  title TEXT NOT NULL,
  reference TEXT,
  -- The card it was given to; kept when the card goes.
  member_id TEXT,
  member_name TEXT NOT NULL,
  -- `account:<uuid>` or `agent:<id>`.
  worker TEXT NOT NULL,
  worker_name TEXT NOT NULL,
  model TEXT,
  effort TEXT,
  tier TEXT,
  state TEXT NOT NULL CHECK (state IN
    ('waiting', 'working', 'asking', 'stopped', 'done', 'closed')),
  rank INTEGER NOT NULL,
  -- CrewQuestion, CrewStop, CrewClosed and CrewChanges as JSON.
  question TEXT,
  stop TEXT,
  outcome TEXT CHECK (outcome IS NULL OR outcome IN ('succeeded', 'failed')),
  summary TEXT,
  closed TEXT,
  changes TEXT,
  depends_on TEXT NOT NULL DEFAULT '[]',
  uses TEXT NOT NULL DEFAULT '[]',
  workspace TEXT NOT NULL CHECK (workspace IN ('own', 'goal')),
  branch TEXT,
  base TEXT,
  worktree TEXT,
  session TEXT,
  has_transcript INTEGER NOT NULL DEFAULT 0 CHECK (has_transcript IN (0, 1)),
  -- From the collaboration before teams: only shown.
  is_read_only INTEGER NOT NULL DEFAULT 0 CHECK (is_read_only IN (0, 1)),
  created_at INTEGER NOT NULL,
  started_at INTEGER,
  settled_at INTEGER,
  since INTEGER NOT NULL
) STRICT;
CREATE INDEX crew_tasks_goal ON crew_tasks(goal_id, state, seq);
CREATE INDEX crew_tasks_project ON crew_tasks(project_id, state, seq);
CREATE INDEX crew_tasks_open ON crew_tasks(state) WHERE state <> 'closed';

CREATE TABLE crew_task_texts (
  task_id TEXT PRIMARY KEY REFERENCES crew_tasks(id) ON DELETE CASCADE,
  spec TEXT NOT NULL,
  report TEXT
) STRICT, WITHOUT ROWID;

CREATE TABLE crew_task_history (
  id INTEGER PRIMARY KEY,
  task_id TEXT NOT NULL REFERENCES crew_tasks(id) ON DELETE CASCADE,
  at INTEGER NOT NULL,
  speaker TEXT CHECK (speaker IS NULL OR speaker IN ('you', 'lead', 'member')),
  what TEXT NOT NULL,
  text TEXT
) STRICT;
CREATE INDEX crew_task_history_task ON crew_task_history(task_id, id);

-- Messages a task's member has not read yet.
CREATE TABLE crew_messages (
  id TEXT PRIMARY KEY,
  task_id TEXT NOT NULL REFERENCES crew_tasks(id) ON DELETE CASCADE,
  speaker TEXT NOT NULL CHECK (speaker IN ('you', 'lead', 'member')),
  text TEXT NOT NULL,
  at INTEGER NOT NULL
) STRICT;
CREATE INDEX crew_messages_task ON crew_messages(task_id, at);

CREATE TABLE crew_message_images (
  message_id TEXT NOT NULL REFERENCES crew_messages(id) ON DELETE CASCADE,
  position INTEGER NOT NULL,
  media_type TEXT NOT NULL,
  -- A TeamImage as JSON.
  view TEXT NOT NULL,
  data BLOB NOT NULL,
  PRIMARY KEY (message_id, position)
) STRICT, WITHOUT ROWID;

-- What a goal's 監工 has not read yet (the daemon writes the text when it hands it over).
CREATE TABLE crew_news (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  goal_id TEXT NOT NULL REFERENCES crew_goals(id) ON DELETE CASCADE,
  kind TEXT NOT NULL,
  task_id TEXT,
  -- JSON the daemon writes and checks.
  body TEXT NOT NULL CHECK (length(CAST(body AS BLOB)) <= 131072),
  -- 0: told when its 監工 next speaks, without waking it.
  wakes INTEGER NOT NULL DEFAULT 1 CHECK (wakes IN (0, 1)),
  at INTEGER NOT NULL
) STRICT;
CREATE INDEX crew_news_goal ON crew_news(goal_id, id);

CREATE TABLE crew_lineups (
  id TEXT PRIMARY KEY CHECK (length(id) = 6 AND substr(id, 1, 1) = 'l'),
  project_id TEXT NOT NULL REFERENCES crew_projects(id) ON DELETE CASCADE,
  goal_id TEXT NOT NULL REFERENCES crew_goals(id) ON DELETE CASCADE,
  conversation TEXT NOT NULL,
  -- JSON the daemon writes and checks: the proposal, and what was applied.
  body TEXT NOT NULL CHECK (length(CAST(body AS BLOB)) <= 131072),
  applied TEXT CHECK (applied IS NULL OR length(CAST(applied AS BLOB)) <= 131072),
  state TEXT NOT NULL CHECK (state IN ('pending', 'applied', 'dismissed', 'superseded')),
  decided_by TEXT CHECK (decided_by IS NULL OR decided_by IN ('user', 'lead')),
  created_at INTEGER NOT NULL,
  decided_at INTEGER
) STRICT;
CREATE INDEX crew_lineups_project ON crew_lineups(project_id, created_at);

-- 全部暫停: one row while all work is paused.
CREATE TABLE crew_pause (
  id INTEGER PRIMARY KEY CHECK (id = 1),
  since INTEGER NOT NULL
) STRICT;

-- Workers at a usage limit, or that cannot work at all: `account:<uuid>` or `agent:<id>`.
CREATE TABLE crew_worker_states (
  worker TEXT PRIMARY KEY CHECK (worker LIKE 'account:%' OR worker LIKE 'agent:%'),
  state TEXT NOT NULL CHECK (state IN ('resting', 'unavailable')),
  until INTEGER,
  problem TEXT,
  detail TEXT,
  since INTEGER NOT NULL
) STRICT, WITHOUT ROWID;

-- `converted_at`, and `converted_teams`: a JSON array of the old teams the conversion took, whose
-- work the old scheduling leaves alone for good, whatever becomes of their projects.
CREATE TABLE crew_meta (
  key TEXT PRIMARY KEY,
  value TEXT NOT NULL
) STRICT, WITHOUT ROWID;
