-- Agent CLIs from Claude Manager's catalog join the kinds of agents: kind 'cli', with the
-- catalog id (such as 'opencode') in `cli`. SQLite cannot change a CHECK, so host_agents is
-- rebuilt as in 0025, keeping the main accounts' lists aside while it is.
CREATE TABLE team_agents_kept AS SELECT instance_id, agent_id, position FROM team_agents;
DROP TABLE team_agents;

CREATE TABLE host_agents_v4 (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL COLLATE NOCASE UNIQUE,
  kind TEXT NOT NULL
    CHECK (kind IN ('codex', 'claude_code', 'gemini', 'antigravity', 'custom', 'cli')),
  -- Which catalog CLI a 'cli' agent is; NULL for every other kind.
  cli TEXT CHECK ((kind = 'cli') = (cli IS NOT NULL)),
  program TEXT NOT NULL,
  args TEXT NOT NULL DEFAULT '[]',
  model TEXT,
  -- Passed to the agent's own setting; NULL uses the agent's default.
  effort TEXT,
  concurrency INTEGER NOT NULL CHECK (concurrency >= 1),
  version TEXT,
  created_at INTEGER NOT NULL
) STRICT;
INSERT INTO host_agents_v4
  (id, name, kind, cli, program, args, model, effort, concurrency, version, created_at)
SELECT id, name, kind, NULL, program, args, model, effort, concurrency, version, created_at
FROM host_agents;
DROP TABLE host_agents;
ALTER TABLE host_agents_v4 RENAME TO host_agents;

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
