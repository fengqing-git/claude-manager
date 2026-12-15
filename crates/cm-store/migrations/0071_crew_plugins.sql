-- Plugins act in the crew in their own name (`docs/plugins.md`〈協作裡的插件〉): who did it is
-- `plugin`, never the person, with the plugin as the store named it then beside it (JSON: its id,
-- slug and name), so that it still reads once the plugin is renamed or removed.
--
-- SQLite cannot change a column's CHECK, so each such column is copied into a new one, dropped
-- and the new one renamed, as 0068 did; nothing else refers to them. Who wrote a handbook and who
-- decided a lineup keep their CHECK: plugins do neither.

ALTER TABLE crew_task_history ADD COLUMN speaker_wider TEXT
  CHECK (speaker_wider IS NULL OR speaker_wider IN ('you', 'lead', 'member', 'plugin'));
UPDATE crew_task_history SET speaker_wider = speaker;
ALTER TABLE crew_task_history DROP COLUMN speaker;
ALTER TABLE crew_task_history RENAME COLUMN speaker_wider TO speaker;
ALTER TABLE crew_task_history ADD COLUMN plugin TEXT
  CHECK (plugin IS NULL OR length(CAST(plugin AS BLOB)) <= 4096);

ALTER TABLE crew_messages ADD COLUMN speaker_wider TEXT NOT NULL DEFAULT 'you'
  CHECK (speaker_wider IN ('you', 'lead', 'member', 'plugin'));
UPDATE crew_messages SET speaker_wider = speaker;
ALTER TABLE crew_messages DROP COLUMN speaker;
ALTER TABLE crew_messages RENAME COLUMN speaker_wider TO speaker;

ALTER TABLE crew_asks ADD COLUMN answered_by_wider TEXT
  CHECK (answered_by_wider IS NULL OR answered_by_wider IN ('user', 'lead', 'plugin'));
UPDATE crew_asks SET answered_by_wider = answered_by;
ALTER TABLE crew_asks DROP COLUMN answered_by;
ALTER TABLE crew_asks RENAME COLUMN answered_by_wider TO answered_by;
ALTER TABLE crew_asks ADD COLUMN plugin TEXT
  CHECK (plugin IS NULL OR length(CAST(plugin AS BLOB)) <= 4096);

-- The plugin that paused all work, or holds a card; NULL: the person.
ALTER TABLE crew_pause ADD COLUMN plugin TEXT
  CHECK (plugin IS NULL OR length(CAST(plugin AS BLOB)) <= 4096);
ALTER TABLE crew_members ADD COLUMN held_by TEXT
  CHECK (held_by IS NULL OR length(CAST(held_by AS BLOB)) <= 4096);
