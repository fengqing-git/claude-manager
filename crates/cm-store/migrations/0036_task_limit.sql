-- How much of Claude's own work runs at once in each account: the sub-sessions it opens and the
-- delegated tasks the account hands out or works on, together (docs/delegation.md〈上限〉).
-- NULL is automatic, which is what every account had before.
ALTER TABLE instances ADD COLUMN task_limit INTEGER
  CHECK (task_limit IS NULL OR task_limit BETWEEN 1 AND 20);
