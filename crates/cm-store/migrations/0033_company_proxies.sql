-- Accounts whose proxy the company manages: their Linux was signed in to a Claude seat on the
-- monitoring list. The row stays when monitoring stops and goes with the account.
CREATE TABLE company_proxies (
  instance_id TEXT PRIMARY KEY REFERENCES instances(id) ON DELETE CASCADE,
  -- The seat whose proxy revisions the company sends (lowercase hex SHA-256 of its address)
  -- and the last revision put in place; none before the first.
  seat TEXT CHECK (seat IS NULL OR (length(seat) = 64 AND seat NOT GLOB '*[^0-9a-f]*')),
  proxy_revision INTEGER NOT NULL DEFAULT 0
    CHECK (proxy_revision >= 0 AND (seat IS NOT NULL OR proxy_revision = 0)),
  created_at INTEGER NOT NULL
) STRICT;

-- Such an account's proxy only changes to one the company sets: a new row with the hidden
-- placeholder address, hidden in the same transaction. The user can neither switch nor clear it.
CREATE TRIGGER company_proxy_kept BEFORE UPDATE OF proxy_id ON instances
WHEN OLD.proxy_id IS NOT NEW.proxy_id
  AND OLD.id IN (SELECT instance_id FROM company_proxies)
  AND NOT EXISTS (
    SELECT 1 FROM proxies WHERE id = NEW.proxy_id AND host = 'hidden.invalid' AND port = 1)
BEGIN
  SELECT RAISE(ABORT, 'proxy_managed');
END;
