-- The task limit now goes up to 1024 (docs/delegation.md〈上限〉). SQLite cannot change a
-- column's CHECK, so the column is copied into a new one, dropped and the new one renamed;
-- nothing else refers to it. 0038 is taken by another branch; this one goes after it.
ALTER TABLE instances ADD COLUMN task_limit_wider INTEGER
  CHECK (task_limit_wider IS NULL OR task_limit_wider BETWEEN 1 AND 1024);
UPDATE instances SET task_limit_wider = task_limit;
ALTER TABLE instances DROP COLUMN task_limit;
ALTER TABLE instances RENAME COLUMN task_limit_wider TO task_limit;
