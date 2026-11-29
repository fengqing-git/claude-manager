ALTER TABLE browser_identities ADD COLUMN encryption_version INTEGER NOT NULL DEFAULT 0
    CHECK(encryption_version IN (0, 1));
ALTER TABLE browser_identities ADD COLUMN encryption_key_id TEXT
    CHECK((encryption_version = 0 AND encryption_key_id IS NULL)
       OR (encryption_version = 1 AND encryption_key_id IS NOT NULL AND length(encryption_key_id) = 36));
CREATE UNIQUE INDEX browser_encryption_key_ids ON browser_identities(encryption_key_id);

CREATE TABLE browser_key_cleanup (
    key_id TEXT PRIMARY KEY CHECK(length(key_id) = 36)
) STRICT, WITHOUT ROWID;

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
