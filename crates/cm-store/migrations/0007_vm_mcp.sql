CREATE TABLE vm_mcp_catalog (
    instance_id TEXT PRIMARY KEY REFERENCES instances(id) ON DELETE CASCADE,
    snapshot TEXT NOT NULL CHECK(length(snapshot) <= 4194304),
    observed_at INTEGER NOT NULL
) STRICT;
