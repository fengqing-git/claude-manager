-- The Claude Code release an account is held to (`2.1.325`), with Claude Code's own updates off;
-- NULL, the default, follows the latest release. See docs/instance.md.
ALTER TABLE instances ADD COLUMN claude_version TEXT
  CHECK (claude_version IS NULL
    OR (length(claude_version) BETWEEN 5 AND 20 AND claude_version NOT GLOB '*[^0-9.]*'));
