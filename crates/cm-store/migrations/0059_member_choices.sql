-- Each assignment's own model and reasoning effort (docs/role-teams.md〈成員的模型與強度〉):
-- NULL follows the role's default, then the member's own.
ALTER TABLE team_members ADD COLUMN model TEXT
  CHECK (model IS NULL OR length(model) BETWEEN 1 AND 128);
ALTER TABLE team_members ADD COLUMN effort TEXT
  CHECK (effort IS NULL OR length(effort) BETWEEN 1 AND 32);
-- What a task itself asked for when it was handed out, apart from `model` and `effort`, which
-- say what its runs used: each run of a team's task starts on its member's in the role, else
-- on this, then the role's, then the member's own. A task that has run kept only what it ran
-- on, so it gets none and follows those settings from its next run.
ALTER TABLE team_jobs ADD COLUMN asked_model TEXT;
ALTER TABLE team_jobs ADD COLUMN asked_effort TEXT;
UPDATE team_jobs SET asked_model = model, asked_effort = effort WHERE run_started_at IS NULL;
