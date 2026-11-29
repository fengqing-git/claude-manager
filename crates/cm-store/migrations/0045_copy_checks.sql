-- Accounts imported by hand from a copy file that may hold a company-managed Claude seat this
-- user may not copy (`docs/monitoring.md`, 「帳號副本」). `pending`: not yet decided, the copy's
-- Claude address (when it named one) waits for the list; `blocked`: it holds such a seat and
-- must not start here, `email` being that seat. The row goes with the account.
CREATE TABLE copy_checks (
  instance_id TEXT PRIMARY KEY REFERENCES instances(id) ON DELETE CASCADE,
  state TEXT NOT NULL CHECK (state IN ('pending', 'blocked')),
  email TEXT CHECK (email IS NULL OR length(email) BETWEEN 3 AND 254),
  created_at INTEGER NOT NULL,
  CHECK (state = 'pending' OR email IS NOT NULL)
) STRICT;
