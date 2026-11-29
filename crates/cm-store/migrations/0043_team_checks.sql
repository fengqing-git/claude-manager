-- Automatic checks and how often the main account is woken (docs/delegation.md〈自動驗收與喚醒〉).

-- Beside the factory switch: how many automatic send-backs before the main account is woken,
-- and how routine reviews are batched.
ALTER TABLE team_settings
  ADD COLUMN check_rounds INTEGER NOT NULL DEFAULT 3 CHECK (check_rounds BETWEEN 1 AND 10);
ALTER TABLE team_settings
  ADD COLUMN digest_minutes INTEGER NOT NULL DEFAULT 30 CHECK (digest_minutes BETWEEN 0 AND 1440);
ALTER TABLE team_settings
  ADD COLUMN digest_tasks INTEGER NOT NULL DEFAULT 5 CHECK (digest_tasks BETWEEN 1 AND 100);

-- Each project (repository folder) of a main account: its check command (驗收指令).
CREATE TABLE team_projects (
  leader_id TEXT NOT NULL REFERENCES instances(id) ON DELETE CASCADE,
  folder TEXT NOT NULL,
  check_command TEXT,
  check_timeout_minutes INTEGER NOT NULL DEFAULT 10
    CHECK (check_timeout_minutes BETWEEN 1 AND 120),
  PRIMARY KEY (leader_id, folder)
) STRICT;

-- Tasks marked high-risk. Kept apart from team_jobs, which is saved with INSERT OR REPLACE;
-- rows of tasks that are gone are dropped when read.
CREATE TABLE team_job_risks (
  job_id TEXT PRIMARY KEY,
  risk TEXT NOT NULL CHECK (risk IN ('high'))
) STRICT;

-- History may hold `check` entries.
CREATE TABLE team_job_history_v2 (
  id INTEGER PRIMARY KEY,
  job_id TEXT NOT NULL,
  kind TEXT NOT NULL CHECK (kind IN
    ('created', 'attempt', 'review', 'reassigned', 'question', 'answer', 'check')),
  body TEXT NOT NULL,
  created_at INTEGER NOT NULL
) STRICT;
INSERT INTO team_job_history_v2 (id, job_id, kind, body, created_at)
  SELECT id, job_id, kind, body, created_at FROM team_job_history;
DROP TABLE team_job_history;
ALTER TABLE team_job_history_v2 RENAME TO team_job_history;
CREATE INDEX team_job_history_job ON team_job_history(job_id, id);
