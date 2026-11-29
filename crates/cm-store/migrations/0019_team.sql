-- Account collaboration (docs/delegation.md): whether an account may hand tasks to others,
-- and to which, in the order the user listed them. Off until turned on.
CREATE TABLE team_settings (
  instance_id TEXT PRIMARY KEY REFERENCES instances(id) ON DELETE CASCADE,
  enabled INTEGER NOT NULL CHECK (enabled IN (0, 1))
) STRICT, WITHOUT ROWID;

CREATE TABLE team_helpers (
  instance_id TEXT NOT NULL REFERENCES team_settings(instance_id) ON DELETE CASCADE,
  helper_id TEXT NOT NULL REFERENCES instances(id) ON DELETE CASCADE,
  position INTEGER NOT NULL,
  PRIMARY KEY (instance_id, helper_id),
  CHECK (instance_id <> helper_id)
) STRICT, WITHOUT ROWID;
CREATE INDEX team_helpers_helper ON team_helpers(helper_id);

-- Tasks handed from a leader to a helper. Progress stays in the daemon's memory; the full
-- report is a file in the leader's folder.
CREATE TABLE team_jobs (
  id TEXT PRIMARY KEY,
  leader_id TEXT NOT NULL REFERENCES instances(id) ON DELETE CASCADE,
  helper_id TEXT NOT NULL REFERENCES instances(id) ON DELETE CASCADE,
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
  -- The branch's diff stat, commits and uncommitted files when it last finished, as JSON.
  outcome TEXT,
  -- A message for the helper that a pause or stop kept from reaching it; sent with the next
  -- resume or reply.
  pending_message TEXT,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
) STRICT;
CREATE INDEX team_jobs_leader ON team_jobs(leader_id, updated_at);
CREATE INDEX team_jobs_helper ON team_jobs(helper_id);
