-- The saved proxy that connections to this one go through first (docs/proxies.md). The daemon
-- refuses loops and routes that are too long, which take a look at every proxy.
ALTER TABLE proxies ADD COLUMN front_id TEXT REFERENCES proxies(id) ON DELETE RESTRICT
  CHECK (front_id IS NULL OR (hidden = 0 AND front_id <> id));
CREATE INDEX proxies_front ON proxies(front_id);

-- A hidden proxy belongs to the one account it came with, so nothing else goes through it.
CREATE TRIGGER hidden_proxy_not_a_front BEFORE INSERT ON proxies
WHEN NEW.front_id IN (SELECT id FROM proxies WHERE hidden = 1)
BEGIN
  SELECT RAISE(ABORT, 'proxy_managed');
END;

CREATE TRIGGER hidden_proxy_not_a_front_change BEFORE UPDATE OF front_id ON proxies
WHEN NEW.front_id IN (SELECT id FROM proxies WHERE hidden = 1)
BEGIN
  SELECT RAISE(ABORT, 'proxy_managed');
END;

CREATE TRIGGER front_proxy_not_hidden BEFORE UPDATE OF hidden ON proxies
WHEN NEW.hidden = 1 AND EXISTS (SELECT 1 FROM proxies WHERE front_id = NEW.id)
BEGIN
  SELECT RAISE(ABORT, 'proxy_managed');
END;
