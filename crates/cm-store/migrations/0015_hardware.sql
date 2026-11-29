-- The machine profile each account's Linux presents. Filled by a migration hook, which keeps
-- every existing account's derived MAC address so the seed's network configuration still
-- matches.
ALTER TABLE instances ADD COLUMN hardware TEXT NOT NULL DEFAULT '';
