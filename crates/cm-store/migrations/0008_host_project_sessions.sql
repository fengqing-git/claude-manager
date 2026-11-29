ALTER TABLE instances ADD COLUMN sync_host_sessions INTEGER NOT NULL DEFAULT 0 CHECK(sync_host_sessions IN (0, 1));
