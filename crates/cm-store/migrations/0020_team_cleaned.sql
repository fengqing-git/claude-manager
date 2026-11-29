-- Whether a task's worktree was removed with `team.clean`; the task itself stays listed.
ALTER TABLE team_jobs
  ADD COLUMN cleaned INTEGER NOT NULL DEFAULT 0 CHECK (cleaned IN (0, 1));
