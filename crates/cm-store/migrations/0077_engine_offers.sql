-- What the app asked after somebody signed in to an account's Claude Desktop: whether the
-- account's conversations may use that sign-in too (docs/engines.md). One that waits for an
-- answer, and those put off, which are never asked again by themselves. The address in lower
-- case; empty while nobody knows whose the sign-in is.
CREATE TABLE engine_offers (
  instance_id TEXT NOT NULL REFERENCES instances(id) ON DELETE CASCADE,
  email TEXT NOT NULL CHECK (length(CAST(email AS BLOB)) <= 1024),
  is_declined INTEGER NOT NULL CHECK (is_declined IN (0, 1)),
  PRIMARY KEY (instance_id, email)
) STRICT;
