CREATE TABLE browser_local_services (
    instance_id TEXT NOT NULL REFERENCES instances(id) ON DELETE CASCADE,
    target TEXT NOT NULL CHECK(target IN ('guest', 'host')),
    port INTEGER NOT NULL CHECK(port BETWEEN 1 AND 65535),
    enabled INTEGER NOT NULL CHECK(enabled IN (0, 1)),
    PRIMARY KEY(instance_id, target, port)
) STRICT;
CREATE TRIGGER browser_local_services_capacity
BEFORE INSERT ON browser_local_services
WHEN (SELECT count(*) FROM browser_local_services) >= 64
 AND NOT EXISTS (
    SELECT 1 FROM browser_local_services
    WHERE instance_id = NEW.instance_id AND target = NEW.target AND port = NEW.port
 )
BEGIN
    SELECT RAISE(ABORT, 'too many browser local service rules');
END;
