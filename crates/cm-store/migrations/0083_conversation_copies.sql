-- A conversation another account started goes on in a copy of its own id, which Claude Code makes
-- when the person takes it up there. What the copy's record no longer says is kept here: which
-- conversation it goes on from, the folder and the title that one was listed with, the title
-- Claude Code gave the copy instead, and the conversation whose id the folder of the group's
-- shared notes goes by. Every row goes with its account; the original may be deleted before it.
CREATE TABLE conversation_copies (
  instance_id TEXT NOT NULL REFERENCES instances(id) ON DELETE CASCADE,
  session_id TEXT NOT NULL,
  copied_from TEXT NOT NULL,
  notes_id TEXT NOT NULL,
  cwd TEXT,
  title TEXT,
  is_title_custom INTEGER NOT NULL CHECK (is_title_custom IN (0, 1)),
  made_title TEXT,
  copied_at INTEGER NOT NULL,
  PRIMARY KEY (instance_id, session_id),
  CHECK (session_id <> copied_from)
) STRICT, WITHOUT ROWID;
