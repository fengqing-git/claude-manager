-- 協作's operations for the lead and the person (docs/crew.md): project settings and card
-- templates, task scopes, variants, forks, reviews and hand-ins, structured reports, questions for
-- the person, external conditions, and what a task leaves for the next conversation.

-- JSON the daemon writes: hand-in and status commands, member commands, worktree settings and the
-- machine status command. Only the person writes it.
ALTER TABLE crew_projects ADD COLUMN settings TEXT
  CHECK (settings IS NULL OR length(CAST(settings AS BLOB)) <= 65536);
-- JSON the daemon writes: a card's spec template and handbook sections.
ALTER TABLE crew_members ADD COLUMN template TEXT
  CHECK (template IS NULL OR length(CAST(template AS BLOB)) <= 16384);

-- `scope`: a JSON array of path prefixes. `variant`, `review` and `hand_in`: JSON the daemon
-- writes. `standing`: where its latest report said the work stands.
ALTER TABLE crew_tasks ADD COLUMN scope TEXT NOT NULL DEFAULT '[]';
ALTER TABLE crew_tasks ADD COLUMN variant TEXT;
ALTER TABLE crew_tasks ADD COLUMN forked_from TEXT;
ALTER TABLE crew_tasks ADD COLUMN review TEXT;
ALTER TABLE crew_tasks ADD COLUMN standing TEXT CHECK (standing IS NULL OR standing IN
  ('done', 'unverified', 'waiting_external', 'needs_decision', 'failed'));
ALTER TABLE crew_tasks ADD COLUMN hand_in TEXT
  CHECK (hand_in IS NULL OR length(CAST(hand_in AS BLOB)) <= 16384);
-- The latest structured report, as JSON.
ALTER TABLE crew_task_texts ADD COLUMN card TEXT
  CHECK (card IS NULL OR length(CAST(card AS BLOB)) <= 262144);

-- The `CODEX_HOME` a Codex agent runs with; NULL is Codex's own.
ALTER TABLE host_agents ADD COLUMN codex_home TEXT
  CHECK (codex_home IS NULL OR length(CAST(codex_home AS BLOB)) <= 4096);

-- What waits for the person without blocking anyone: the lead's questions (`question`), a report's
-- line for the person (`report`) and approvals worth remembering (`command`).
CREATE TABLE crew_asks (
  id TEXT PRIMARY KEY CHECK (length(id) BETWEEN 4 AND 64),
  goal_id TEXT NOT NULL REFERENCES crew_goals(id) ON DELETE CASCADE,
  task_id TEXT,
  kind TEXT NOT NULL CHECK (kind IN ('question', 'report', 'command')),
  -- JSON the daemon writes and checks.
  body TEXT NOT NULL CHECK (length(CAST(body AS BLOB)) <= 16384),
  state TEXT NOT NULL CHECK (state IN ('open', 'answered', 'dismissed')),
  answer TEXT CHECK (answer IS NULL OR length(CAST(answer AS BLOB)) <= 16384),
  answered_by TEXT CHECK (answered_by IS NULL OR answered_by IN ('user', 'lead')),
  created_at INTEGER NOT NULL,
  answered_at INTEGER
) STRICT;
CREATE INDEX crew_asks_goal ON crew_asks(goal_id, created_at);
CREATE INDEX crew_asks_open ON crew_asks(state) WHERE state = 'open';

-- External conditions: the lead's watches (`task_id` NULL) and members' waits.
CREATE TABLE crew_watches (
  id TEXT PRIMARY KEY CHECK (length(id) BETWEEN 4 AND 64),
  project_id TEXT NOT NULL REFERENCES crew_projects(id) ON DELETE CASCADE,
  goal_id TEXT NOT NULL REFERENCES crew_goals(id) ON DELETE CASCADE,
  task_id TEXT,
  -- JSON the daemon writes: the condition and what it was like when registered.
  condition TEXT NOT NULL CHECK (length(CAST(condition AS BLOB)) <= 16384),
  note TEXT CHECK (note IS NULL OR length(CAST(note AS BLOB)) <= 4096),
  deadline INTEGER NOT NULL,
  state TEXT NOT NULL CHECK (state IN ('pending', 'met', 'expired', 'cancelled')),
  detail TEXT CHECK (detail IS NULL OR length(CAST(detail AS BLOB)) <= 4096),
  created_at INTEGER NOT NULL,
  ended_at INTEGER
) STRICT;
CREATE INDEX crew_watches_project ON crew_watches(project_id, created_at);
CREATE INDEX crew_watches_task ON crew_watches(task_id);
CREATE INDEX crew_watches_pending ON crew_watches(state) WHERE state = 'pending';

-- What a task leaves for the conversation that takes it over (a move or a fork), as JSON.
CREATE TABLE crew_task_digests (
  task_id TEXT PRIMARY KEY REFERENCES crew_tasks(id) ON DELETE CASCADE,
  body TEXT NOT NULL CHECK (length(CAST(body AS BLOB)) <= 65536),
  at INTEGER NOT NULL
) STRICT, WITHOUT ROWID;

-- The files each task changed, for search and scope warnings.
CREATE TABLE crew_task_paths (
  task_id TEXT NOT NULL REFERENCES crew_tasks(id) ON DELETE CASCADE,
  path TEXT NOT NULL CHECK (length(CAST(path AS BLOB)) <= 4096),
  PRIMARY KEY (task_id, path)
) STRICT, WITHOUT ROWID;
