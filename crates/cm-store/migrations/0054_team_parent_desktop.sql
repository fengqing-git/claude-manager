-- Whether the conversation a task was handed out in is in Claude Desktop (桌面版) in the main
-- account's Linux (docs/delegation.md〈從桌面版派工〉): Claude Manager cannot type its news
-- there, so it goes with that conversation's next team call, and its background review waits
-- while Claude Desktop is open. Tasks from before are not.
ALTER TABLE team_jobs ADD COLUMN parent_desktop INTEGER NOT NULL DEFAULT 0
  CHECK (parent_desktop IN (0, 1));
