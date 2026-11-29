CREATE TABLE port_forwards (
    id TEXT PRIMARY KEY,
    instance_id TEXT NOT NULL REFERENCES instances(id) ON DELETE CASCADE,
    bind_address TEXT NOT NULL CHECK(length(bind_address) <= 15),
    host_port INTEGER NOT NULL CHECK(host_port BETWEEN 1 AND 65535),
    guest_port INTEGER NOT NULL CHECK(guest_port BETWEEN 1 AND 65535),
    enabled INTEGER NOT NULL CHECK(enabled IN (0, 1))
) STRICT;
CREATE UNIQUE INDEX port_forwards_enabled_binding ON port_forwards(bind_address, host_port) WHERE enabled = 1;
CREATE TRIGGER port_forwards_capacity
BEFORE INSERT ON port_forwards
WHEN (SELECT count(*) FROM port_forwards) >= 64
 AND NOT EXISTS (SELECT 1 FROM port_forwards WHERE id = NEW.id)
BEGIN
    SELECT RAISE(ABORT, 'too many TCP forwarding rules');
END;
