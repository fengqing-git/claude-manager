-- How an account's time zone and language go with where its proxy exits (docs/proxies.md): both
-- follow it ('both') or are the person's own ('own'), as the person said; only the time zone
-- follows ('timezone') where nobody ever said; NULL until something is decided.
ALTER TABLE instances ADD COLUMN region_follow TEXT
  CHECK (region_follow IS NULL OR region_follow IN ('timezone', 'both', 'own'));
-- The proxy whose exit the time zone was confirmed by. It counts only while the account has it.
ALTER TABLE instances ADD COLUMN region_proxy_id TEXT REFERENCES proxies(id) ON DELETE SET NULL;
-- The time zone from before following was assumed, for an owner who later says it was chosen.
ALTER TABLE instances ADD COLUMN region_before TEXT;
