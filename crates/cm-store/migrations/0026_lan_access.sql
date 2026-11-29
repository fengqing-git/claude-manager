-- Whether the account's Linux may reach private (LAN) addresses directly from this computer.
-- Off for existing accounts; restores and imports always turn it off again.
ALTER TABLE instances ADD COLUMN lan_access INTEGER NOT NULL DEFAULT 0 CHECK(lan_access IN (0, 1));
