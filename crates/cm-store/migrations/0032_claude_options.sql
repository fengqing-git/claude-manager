-- The Claude Code launch options each account adds to its new `claude` sessions, as a JSON
-- array of ids from the daemon's catalog, such as '["chrome"]'. Existing accounts start with
-- none. Ids a newer version wrote stay in the column and are ignored.
ALTER TABLE instances ADD COLUMN claude_options TEXT NOT NULL DEFAULT '[]'
  CHECK (json_valid(claude_options) AND json_type(claude_options) = 'array');
