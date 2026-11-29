-- SSH servers registered once in Claude Manager (docs/ssh-servers.md). The password or private
-- key lives in the keychain as `ssh:<id>`; a key's public half is kept here to show and install.
CREATE TABLE ssh_servers (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL UNIQUE COLLATE NOCASE,
  host TEXT NOT NULL,
  port INTEGER NOT NULL CHECK (port BETWEEN 1 AND 65535),
  user TEXT NOT NULL,
  auth_kind TEXT NOT NULL CHECK (auth_kind IN ('password', 'key')),
  key_algorithm TEXT,
  key_fingerprint TEXT,
  public_key TEXT,
  key_origin TEXT CHECK (key_origin IN ('imported', 'generated')),
  -- Only a record of how it was imported: the key is stored decrypted, the passphrase nowhere.
  key_has_passphrase INTEGER NOT NULL DEFAULT 0 CHECK (key_has_passphrase IN (0, 1)),
  route_kind TEXT NOT NULL CHECK (route_kind IN ('direct', 'jump', 'proxy')),
  jump_server_id TEXT REFERENCES ssh_servers(id) ON DELETE RESTRICT,
  proxy_id TEXT REFERENCES proxies(id) ON DELETE RESTRICT,
  -- The OpenSSH host key line the user trusted; nothing signs in until there is one.
  host_key TEXT,
  note TEXT NOT NULL DEFAULT '',
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL,
  CHECK (
    (auth_kind = 'password' AND key_algorithm IS NULL AND key_fingerprint IS NULL
      AND public_key IS NULL AND key_origin IS NULL AND key_has_passphrase = 0)
    OR (auth_kind = 'key' AND key_algorithm IS NOT NULL AND key_fingerprint IS NOT NULL
      AND public_key IS NOT NULL AND key_origin IS NOT NULL)
  ),
  CHECK (
    (route_kind = 'direct' AND jump_server_id IS NULL AND proxy_id IS NULL)
    OR (route_kind = 'jump' AND jump_server_id IS NOT NULL AND proxy_id IS NULL)
    OR (route_kind = 'proxy' AND proxy_id IS NOT NULL AND jump_server_id IS NULL)
  ),
  CHECK (jump_server_id <> id)
) STRICT;
CREATE INDEX ssh_servers_jump ON ssh_servers(jump_server_id);
CREATE INDEX ssh_servers_proxy ON ssh_servers(proxy_id);

-- Accounts whose Claude may use a server. New servers start without any.
CREATE TABLE ssh_server_access (
  server_id TEXT NOT NULL REFERENCES ssh_servers(id) ON DELETE CASCADE,
  instance_id TEXT NOT NULL REFERENCES instances(id) ON DELETE CASCADE,
  PRIMARY KEY (server_id, instance_id)
) STRICT, WITHOUT ROWID;
CREATE INDEX ssh_server_access_instance ON ssh_server_access(instance_id);
