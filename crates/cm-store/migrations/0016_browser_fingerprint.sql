DROP TRIGGER browser_key_cleanup_after_delete;
DROP TRIGGER browser_key_cleanup_prevents_insert_reuse;
DROP TRIGGER browser_key_cleanup_prevents_update_reuse;

CREATE TABLE browser_identities_v2 (
    instance_id TEXT PRIMARY KEY REFERENCES instances(id) ON DELETE CASCADE,
    seed BLOB NOT NULL UNIQUE CHECK(length(seed) = 32),
    algorithm_version INTEGER NOT NULL CHECK(algorithm_version IN (1, 2)),
    encryption_version INTEGER NOT NULL DEFAULT 0 CHECK(encryption_version IN (0, 1)),
    encryption_key_id TEXT
        CHECK((encryption_version = 0 AND encryption_key_id IS NULL)
           OR (encryption_version = 1 AND encryption_key_id IS NOT NULL AND length(encryption_key_id) = 36))
) STRICT;

INSERT INTO browser_identities_v2
    (instance_id, seed, algorithm_version, encryption_version, encryption_key_id)
SELECT instance_id, seed, algorithm_version, encryption_version, encryption_key_id
FROM browser_identities;

DROP TABLE browser_identities;
ALTER TABLE browser_identities_v2 RENAME TO browser_identities;
CREATE UNIQUE INDEX browser_encryption_key_ids ON browser_identities(encryption_key_id);

CREATE TRIGGER browser_key_cleanup_after_delete
AFTER DELETE ON browser_identities WHEN OLD.encryption_key_id IS NOT NULL
BEGIN
    INSERT OR IGNORE INTO browser_key_cleanup(key_id) VALUES(OLD.encryption_key_id);
END;

CREATE TRIGGER browser_key_cleanup_prevents_insert_reuse
BEFORE INSERT ON browser_identities
WHEN NEW.encryption_key_id IS NOT NULL
 AND EXISTS(SELECT 1 FROM browser_key_cleanup WHERE key_id = NEW.encryption_key_id)
BEGIN
    SELECT RAISE(ABORT, 'browser key reference is pending deletion');
END;

CREATE TRIGGER browser_key_cleanup_prevents_update_reuse
BEFORE UPDATE OF encryption_key_id ON browser_identities
WHEN NEW.encryption_key_id IS NOT NULL
 AND EXISTS(SELECT 1 FROM browser_key_cleanup WHERE key_id = NEW.encryption_key_id)
BEGIN
    SELECT RAISE(ABORT, 'browser key reference is pending deletion');
END;
