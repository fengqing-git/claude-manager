-- A phone that works a conversation's terminal (docs/daemon-chat/remote.md, 第三期契約): the copy
-- of its switch for the terminal (the keychain decides, as for the other switches; off until
-- turned on), and the features it asked for in its last `computer.get`, as their contract words
-- joined with spaces, so that the settings can tell a phone whose app cannot use the terminal
-- yet. A row from before has neither, as its phone, which did not know them, did.
ALTER TABLE remote_phones ADD COLUMN can_terminal INTEGER NOT NULL DEFAULT 0
  CHECK (can_terminal IN (0, 1));
ALTER TABLE remote_phones ADD COLUMN features TEXT NOT NULL DEFAULT ''
  CHECK (length(features) <= 256);

-- How many of what an entry records, where it records a count: the keys a phone pressed in a
-- terminal, or the size class of the text it sent there. Never the keys or the text.
ALTER TABLE remote_audit ADD COLUMN amount INTEGER CHECK (amount IS NULL OR amount >= 0);
