CREATE TABLE browser_identities (
    instance_id TEXT PRIMARY KEY REFERENCES instances(id) ON DELETE CASCADE,
    seed BLOB NOT NULL UNIQUE CHECK(length(seed) = 32),
    algorithm_version INTEGER NOT NULL CHECK(algorithm_version = 1)
) STRICT;
