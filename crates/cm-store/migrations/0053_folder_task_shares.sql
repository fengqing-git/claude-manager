-- What a collaboration task changed about an account's access to a folder
-- (docs/delegation.md〈自動共用資料夾〉): `shared` when it let the account see the folder,
-- `writable` when it let an account that only read it change it. Its main account, the task's
-- id, its label (`T-0012`) and when. Empty when the user set the access; a change the user
-- makes to whether the account only reads the folder clears it, and the marks go with the
-- access row when the user takes the account off the folder.
ALTER TABLE folder_access ADD COLUMN task_change TEXT
  CHECK (task_change IS NULL OR task_change IN ('shared', 'writable'));
ALTER TABLE folder_access ADD COLUMN task_leader TEXT;
ALTER TABLE folder_access ADD COLUMN task_job TEXT;
ALTER TABLE folder_access ADD COLUMN task_label TEXT;
ALTER TABLE folder_access ADD COLUMN task_at INTEGER;
