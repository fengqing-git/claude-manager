-- Antigravity CLI joins the kinds of agents. SQLite cannot change a CHECK, so host_agents is
-- rebuilt as in 0023, keeping the main accounts' lists aside while it is.
CREATE TABLE team_agents_kept AS SELECT instance_id, agent_id, position FROM team_agents;
DROP TABLE team_agents;

CREATE TABLE host_agents_v3 (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL COLLATE NOCASE UNIQUE,
  kind TEXT NOT NULL CHECK (kind IN ('codex', 'claude_code', 'gemini', 'antigravity', 'custom')),
  program TEXT NOT NULL,
  args TEXT NOT NULL DEFAULT '[]',
  model TEXT,
  -- Passed to the agent's own setting; NULL uses the agent's default.
  effort TEXT,
  concurrency INTEGER NOT NULL CHECK (concurrency >= 1),
  version TEXT,
  created_at INTEGER NOT NULL
) STRICT;
INSERT INTO host_agents_v3
  (id, name, kind, program, args, model, effort, concurrency, version, created_at)
SELECT id, name, kind, program, args, model, effort, concurrency, version, created_at
FROM host_agents;
DROP TABLE host_agents;
ALTER TABLE host_agents_v3 RENAME TO host_agents;

CREATE TABLE team_agents (
  instance_id TEXT NOT NULL REFERENCES team_settings(instance_id) ON DELETE CASCADE,
  agent_id TEXT NOT NULL REFERENCES host_agents(id) ON DELETE CASCADE,
  position INTEGER NOT NULL,
  PRIMARY KEY (instance_id, agent_id)
) STRICT, WITHOUT ROWID;
CREATE INDEX team_agents_agent ON team_agents(agent_id);
INSERT INTO team_agents (instance_id, agent_id, position)
SELECT instance_id, agent_id, position FROM team_agents_kept;
DROP TABLE team_agents_kept;
