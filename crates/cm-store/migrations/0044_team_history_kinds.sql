-- History may hold `retry` (a retry asked for) and `cancelled` (who cancelled) entries.
CREATE TABLE team_job_history_v3 (
  id INTEGER PRIMARY KEY,
  job_id TEXT NOT NULL,
  kind TEXT NOT NULL CHECK (kind IN
    ('created', 'attempt', 'review', 'reassigned', 'question', 'answer', 'check', 'retry',
     'cancelled')),
  body TEXT NOT NULL,
  created_at INTEGER NOT NULL
) STRICT;
INSERT INTO team_job_history_v3 (id, job_id, kind, body, created_at)
  SELECT id, job_id, kind, body, created_at FROM team_job_history;
DROP TABLE team_job_history;
ALTER TABLE team_job_history_v3 RENAME TO team_job_history;
CREATE INDEX team_job_history_job ON team_job_history(job_id, id);
