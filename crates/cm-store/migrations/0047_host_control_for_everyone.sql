-- Claude Manager's own `host` server is on for every account; nothing chooses accounts for it.
DELETE FROM mcp_enabled WHERE server_id = 'builtin:hostctl';
