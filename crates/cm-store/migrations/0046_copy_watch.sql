-- Every account imported by hand from a copy file is now watched for as long as it exists
-- (`docs/monitoring.md`, 「帳號副本」). `watching` replaces `pending`: the account may start, and
-- `email` is the Claude address last seen in its Linux (or that the copy named), none while
-- nobody is signed in; `blocked` stays. SQLite cannot change a CHECK, so the table is copied
-- into a new one; nothing refers to it. A test build applied 0045 already, so it stays as it was.
CREATE TABLE copy_checks_watched (
  instance_id TEXT PRIMARY KEY REFERENCES instances(id) ON DELETE CASCADE,
  state TEXT NOT NULL CHECK (state IN ('watching', 'blocked')),
  email TEXT CHECK (email IS NULL OR length(email) BETWEEN 3 AND 254),
  created_at INTEGER NOT NULL,
  CHECK (state = 'watching' OR email IS NOT NULL)
) STRICT;
INSERT INTO copy_checks_watched (instance_id, state, email, created_at)
  SELECT instance_id, CASE state WHEN 'blocked' THEN 'blocked' ELSE 'watching' END, email,
    created_at
  FROM copy_checks;
DROP TABLE copy_checks;
ALTER TABLE copy_checks_watched RENAME TO copy_checks;

-- The last list of seats this user may not copy the server sent (`restricted`), kept across
-- sign-outs and a missing list until a new one replaces it: the salt and every hash, each 64
-- lowercase hex digits, one after another. No row: never fetched here.
CREATE TABLE copy_restrictions (
  id INTEGER PRIMARY KEY CHECK (id = 1),
  salt TEXT NOT NULL CHECK (length(salt) = 64),
  hashes TEXT NOT NULL CHECK (length(hashes) % 64 = 0),
  updated_at INTEGER NOT NULL
) STRICT;
