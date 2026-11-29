-- A hidden proxy came with an imported account copy. Its address and credentials live only in
-- the secret store (`hidden-proxy:<id>`); the row keeps a fixed placeholder address.
ALTER TABLE proxies ADD COLUMN hidden INTEGER NOT NULL DEFAULT 0
  CHECK (hidden IN (0, 1) AND (hidden = 0 OR (host = 'hidden.invalid' AND port = 1)));

-- A hidden proxy belongs to the one account it came with: no other account or SSH server may
-- use it, that account can't switch away from it, and it never becomes visible again.
CREATE TRIGGER hidden_proxy_not_reused BEFORE INSERT ON instances
WHEN NEW.proxy_id IN (SELECT id FROM proxies WHERE hidden = 1)
BEGIN
  SELECT RAISE(ABORT, 'proxy_managed');
END;

CREATE TRIGGER hidden_proxy_kept BEFORE UPDATE OF proxy_id ON instances
WHEN OLD.proxy_id IS NOT NEW.proxy_id
  AND (OLD.proxy_id IN (SELECT id FROM proxies WHERE hidden = 1)
    OR NEW.proxy_id IN (SELECT id FROM proxies WHERE hidden = 1))
BEGIN
  SELECT RAISE(ABORT, 'proxy_managed');
END;

CREATE TRIGGER hidden_proxy_not_for_ssh BEFORE INSERT ON ssh_servers
WHEN NEW.proxy_id IN (SELECT id FROM proxies WHERE hidden = 1)
BEGIN
  SELECT RAISE(ABORT, 'proxy_managed');
END;

CREATE TRIGGER hidden_proxy_not_for_ssh_change BEFORE UPDATE OF proxy_id ON ssh_servers
WHEN NEW.proxy_id IN (SELECT id FROM proxies WHERE hidden = 1)
BEGIN
  SELECT RAISE(ABORT, 'proxy_managed');
END;

CREATE TRIGGER hidden_proxy_flag BEFORE UPDATE OF hidden ON proxies
WHEN OLD.hidden = 1 AND NEW.hidden = 0
  OR NEW.hidden = 1 AND OLD.hidden = 0 AND (
    (SELECT count(*) FROM instances WHERE proxy_id = NEW.id) > 1
    OR EXISTS (SELECT 1 FROM ssh_servers WHERE proxy_id = NEW.id))
BEGIN
  SELECT RAISE(ABORT, 'proxy_managed');
END;

-- Accounts imported from a company delivery. Only these take proxy replacements from the
-- server; the row goes with the account.
CREATE TABLE managed_accounts (
  instance_id TEXT PRIMARY KEY REFERENCES instances(id) ON DELETE CASCADE,
  delivery_id TEXT NOT NULL UNIQUE,
  -- The server's proxy revision last applied here (0: the copy's own proxy), and the last one
  -- the server was told about.
  proxy_revision INTEGER NOT NULL DEFAULT 0 CHECK (proxy_revision >= 0),
  acknowledged_revision INTEGER NOT NULL DEFAULT 0
    CHECK (acknowledged_revision BETWEEN 0 AND proxy_revision),
  -- The server was told the import worked.
  reported INTEGER NOT NULL DEFAULT 0 CHECK (reported IN (0, 1)),
  created_at INTEGER NOT NULL
) STRICT;
