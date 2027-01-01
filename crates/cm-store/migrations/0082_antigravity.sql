-- Google's Antigravity beside Claude and Codex (docs/data-model.md). SQLite cannot change a
-- column's CHECK, so each such column is copied into a new one, dropped and the new one renamed,
-- as 0068 did; nothing else refers to them.
--
-- The order matters: `has_codex` gives up "at least one of them" first, and the column added last
-- takes it over. Added while the others are still 0, a column that asks for one of them refuses
-- the accounts that have Codex alone, and the whole upgrade with them.
ALTER TABLE instances ADD COLUMN has_codex_wider INTEGER NOT NULL DEFAULT 0
  CHECK (has_codex_wider IN (0, 1));
UPDATE instances SET has_codex_wider = has_codex;
ALTER TABLE instances DROP COLUMN has_codex;
ALTER TABLE instances RENAME COLUMN has_codex_wider TO has_codex;
ALTER TABLE instances ADD COLUMN has_antigravity INTEGER NOT NULL DEFAULT 0
  CHECK (has_antigravity IN (0, 1) AND has_claude + has_codex + has_antigravity > 0);

ALTER TABLE crew_members ADD COLUMN provider_wider TEXT NOT NULL DEFAULT 'claude'
  CHECK (provider_wider IN ('claude', 'codex', 'antigravity'));
UPDATE crew_members SET provider_wider = provider;
ALTER TABLE crew_members DROP COLUMN provider;
ALTER TABLE crew_members RENAME COLUMN provider_wider TO provider;

ALTER TABLE crew_goals ADD COLUMN lead_provider_wider TEXT NOT NULL DEFAULT 'claude'
  CHECK (lead_provider_wider IN ('claude', 'codex', 'antigravity'));
UPDATE crew_goals SET lead_provider_wider = lead_provider;
ALTER TABLE crew_goals DROP COLUMN lead_provider;
ALTER TABLE crew_goals RENAME COLUMN lead_provider_wider TO lead_provider;

-- What `codex_accounts` is to Codex, for every provider after it: as last seen, for when the
-- account's Linux is off. Never a key or a token: `sign_in` says that a key is kept, and the host
-- it goes to. `provider` is part of the key, so a list of them here could never be widened.
CREATE TABLE provider_accounts (
  instance_id TEXT NOT NULL REFERENCES instances(id) ON DELETE CASCADE,
  provider TEXT NOT NULL CHECK (length(provider) BETWEEN 1 AND 32),
  version TEXT,
  sign_in TEXT CHECK (length(CAST(sign_in AS BLOB)) <= 4096),
  -- Why nobody can work with it though somebody is signed in, such as its own words where the
  -- provider switched the account off.
  problem TEXT CHECK (length(CAST(problem AS BLOB)) <= 16384),
  models TEXT CHECK (length(CAST(models AS BLOB)) <= 262144),
  quota TEXT CHECK (length(CAST(quota AS BLOB)) <= 16384),
  -- Most of its programs that run at once; NULL is as many as is usual for the provider.
  chat_limit INTEGER CHECK (chat_limit BETWEEN 1 AND 1024),
  PRIMARY KEY (instance_id, provider)
) STRICT, WITHOUT ROWID;

-- Whose each conversation is, written before its first message; one that is neither here nor in
-- `codex_threads` is Claude's. An empty preview: it began with nothing but a paste. A headless one
-- ran without anybody, and nobody took it up here. `wants_delete`: the person deleted it here, and
-- its provider still has it: in no list until it is gone.
CREATE TABLE provider_conversations (
  instance_id TEXT NOT NULL REFERENCES instances(id) ON DELETE CASCADE,
  conversation_id TEXT NOT NULL CHECK (length(conversation_id) BETWEEN 1 AND 128),
  provider TEXT NOT NULL CHECK (length(provider) BETWEEN 1 AND 32),
  cwd TEXT NOT NULL,
  title TEXT,
  preview TEXT,
  is_headless INTEGER NOT NULL DEFAULT 0 CHECK (is_headless IN (0, 1)),
  wants_delete INTEGER NOT NULL DEFAULT 0 CHECK (wants_delete IN (0, 1)),
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL,
  PRIMARY KEY (instance_id, conversation_id)
) STRICT;
CREATE INDEX provider_conversations_newest
  ON provider_conversations(instance_id, provider, updated_at);
