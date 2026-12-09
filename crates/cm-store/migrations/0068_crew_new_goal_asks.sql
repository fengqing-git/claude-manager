-- A goal another goal's lead opened tells the person once (`new_goal`, docs/crew.md〈監工開的目標〉).
-- SQLite cannot change a column's CHECK, so the column is copied into a new one, dropped and the
-- new one renamed; nothing else refers to it.
ALTER TABLE crew_asks ADD COLUMN kind_wider TEXT NOT NULL DEFAULT 'question'
  CHECK (kind_wider IN ('question', 'report', 'command', 'new_goal'));
UPDATE crew_asks SET kind_wider = kind;
ALTER TABLE crew_asks DROP COLUMN kind;
ALTER TABLE crew_asks RENAME COLUMN kind_wider TO kind;
