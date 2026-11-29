//! SSH servers registered in Claude Manager and the accounts that may use them. Passwords and
//! private keys live in the keychain (`ssh:<id>`), never here.

use cm_model::{InstanceId, ProxyId, SshServerId};
use jiff::Timestamp;
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::Store;
use crate::convert::{converted, millis, parsed, timestamp};
use crate::error::StoreError;

/// One registered server. The daemon validates the fields; the store keeps them as given.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SshServerRecord {
    pub id: SshServerId,
    /// Unique ignoring case.
    pub name: String,
    pub host: String,
    pub port: u16,
    pub user: String,
    pub auth: SshAuthRecord,
    pub route: SshRouteRecord,
    /// The OpenSSH host key line the user trusted.
    pub host_key: Option<String>,
    pub note: String,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

/// How the daemon signs in. The secret itself is in the keychain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SshAuthRecord {
    Password,
    Key {
        algorithm: String,
        fingerprint: String,
        public_key: String,
        /// `imported` or `generated`.
        origin: String,
        /// Whether the imported key had a passphrase; the passphrase is kept nowhere.
        has_passphrase: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SshRouteRecord {
    Direct,
    /// Through another registered server.
    Jump(SshServerId),
    /// Through a SOCKS5 proxy.
    Proxy(ProxyId),
}

const COLUMNS: &str = "id, name, host, port, user, auth_kind, key_algorithm, key_fingerprint, \
     public_key, key_origin, key_has_passphrase, route_kind, jump_server_id, proxy_id, host_key, \
     note, created_at, updated_at";

/// A value the table's CHECK constraints should have kept out.
#[derive(Debug, thiserror::Error)]
#[error("unexpected value {0:?}")]
struct Unexpected(String);

impl Store {
    /// Every server, by name ignoring case.
    pub fn list_ssh_servers(&self) -> Result<Vec<SshServerRecord>, StoreError> {
        let mut statement = self.conn.prepare(&format!(
            "SELECT {COLUMNS} FROM ssh_servers ORDER BY name COLLATE NOCASE, id"
        ))?;
        let servers = statement
            .query_map([], server_from_row)?
            .collect::<Result<_, _>>()?;
        Ok(servers)
    }

    pub fn ssh_server(&self, id: SshServerId) -> Result<Option<SshServerRecord>, StoreError> {
        Ok(self
            .conn
            .query_row(
                &format!("SELECT {COLUMNS} FROM ssh_servers WHERE id = ?1"),
                [id.to_string()],
                server_from_row,
            )
            .optional()?)
    }

    /// Adds `server` usable by `accounts`. Fails with `NameTaken` when another server has the
    /// name ignoring case, and with `NotFound` when the jump server, proxy or an account is
    /// missing.
    pub fn create_ssh_server(
        &mut self,
        server: &SshServerRecord,
        accounts: &[InstanceId],
    ) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        require_free_name(&tx, &server.name, server.id)?;
        require_route(&tx, server.route)?;
        write(&tx, INSERT, server)?;
        insert_access(&tx, server.id, accounts)?;
        tx.commit()?;
        Ok(())
    }

    /// Replaces everything but the id, the creation time and the accounts.
    pub fn update_ssh_server(&mut self, server: &SshServerRecord) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        require_server(&tx, server.id)?;
        require_free_name(&tx, &server.name, server.id)?;
        require_route(&tx, server.route)?;
        write(&tx, UPDATE, server)?;
        tx.commit()?;
        Ok(())
    }

    /// Deletes the server and who may use it. Refused with [`StoreError::SshServerInUse`]
    /// while another server jumps through it.
    pub fn delete_ssh_server(&mut self, id: SshServerId) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        let servers = jumping_through(&tx, id)?;
        if !servers.is_empty() {
            return Err(StoreError::SshServerInUse { servers });
        }
        if tx.execute("DELETE FROM ssh_servers WHERE id = ?1", [id.to_string()])? == 0 {
            return Err(not_found(id));
        }
        tx.commit()?;
        Ok(())
    }

    /// Names of the servers that jump through `id`, by name.
    pub fn ssh_servers_jumping_through(&self, id: SshServerId) -> Result<Vec<String>, StoreError> {
        jumping_through(&self.conn, id)
    }

    /// Names of the servers that connect through `proxy`, by name.
    pub fn ssh_servers_using_proxy(&self, proxy: ProxyId) -> Result<Vec<String>, StoreError> {
        using_proxy(&self.conn, proxy)
    }

    /// Every (server, account) that may use it, by server and then in account order.
    pub fn ssh_server_access(&self) -> Result<Vec<(SshServerId, InstanceId)>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT access.server_id, access.instance_id FROM ssh_server_access AS access \
             JOIN instances ON instances.id = access.instance_id \
             ORDER BY access.server_id, instances.sort_order, instances.slot",
        )?;
        let rows = statement
            .query_map([], |row| {
                Ok((
                    parsed(row, "server_id", str::parse::<SshServerId>)?,
                    parsed(row, "instance_id", str::parse::<InstanceId>)?,
                ))
            })?
            .collect::<Result<_, _>>()?;
        Ok(rows)
    }

    /// Replaces the accounts that may use `id`. Fails with `NotFound` when the server or an
    /// account is missing, changing nothing.
    pub fn set_ssh_server_access(
        &mut self,
        id: SshServerId,
        accounts: &[InstanceId],
    ) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        require_server(&tx, id)?;
        tx.execute(
            "DELETE FROM ssh_server_access WHERE server_id = ?1",
            [id.to_string()],
        )?;
        insert_access(&tx, id, accounts)?;
        tx.commit()?;
        Ok(())
    }
}

/// Names of the servers that connect through `proxy`.
pub(crate) fn using_proxy(conn: &Connection, proxy: ProxyId) -> Result<Vec<String>, StoreError> {
    names(
        conn,
        "SELECT name FROM ssh_servers WHERE proxy_id = ?1 ORDER BY name COLLATE NOCASE",
        &proxy.to_string(),
    )
}

/// Deletes every server, jump routes first so no RESTRICT reference is left behind. Returns
/// their ids, by name.
pub(crate) fn erase_all(conn: &Connection) -> Result<Vec<SshServerId>, StoreError> {
    let mut statement = conn.prepare("SELECT id FROM ssh_servers ORDER BY name COLLATE NOCASE")?;
    let ids = statement
        .query_map([], |row| parsed(row, "id", str::parse::<SshServerId>))?
        .collect::<Result<_, _>>()?;
    drop(statement);
    conn.execute(
        "UPDATE ssh_servers SET route_kind = 'direct', jump_server_id = NULL, proxy_id = NULL \
         WHERE route_kind <> 'direct'",
        [],
    )?;
    conn.execute("DELETE FROM ssh_servers", [])?;
    Ok(ids)
}

fn jumping_through(conn: &Connection, id: SshServerId) -> Result<Vec<String>, StoreError> {
    names(
        conn,
        "SELECT name FROM ssh_servers WHERE jump_server_id = ?1 ORDER BY name COLLATE NOCASE",
        &id.to_string(),
    )
}

fn names(conn: &Connection, sql: &str, key: &str) -> Result<Vec<String>, StoreError> {
    let mut statement = conn.prepare(sql)?;
    let names = statement
        .query_map([key], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    Ok(names)
}

const INSERT: &str = "INSERT INTO ssh_servers (id, name, host, port, user, auth_kind, \
     key_algorithm, key_fingerprint, public_key, key_origin, key_has_passphrase, route_kind, \
     jump_server_id, proxy_id, host_key, note, created_at, updated_at) \
     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18)";

// ?17, the creation time, is bound but never changes.
const UPDATE: &str = "UPDATE ssh_servers SET name = ?2, host = ?3, port = ?4, user = ?5, \
     auth_kind = ?6, key_algorithm = ?7, key_fingerprint = ?8, public_key = ?9, key_origin = ?10, \
     key_has_passphrase = ?11, route_kind = ?12, jump_server_id = ?13, proxy_id = ?14, \
     host_key = ?15, note = ?16, updated_at = ?18 WHERE id = ?1";

fn write(conn: &Connection, sql: &str, server: &SshServerRecord) -> Result<(), StoreError> {
    let (auth_kind, algorithm, fingerprint, public_key, origin, has_passphrase) = match &server.auth
    {
        SshAuthRecord::Password => ("password", None, None, None, None, false),
        SshAuthRecord::Key {
            algorithm,
            fingerprint,
            public_key,
            origin,
            has_passphrase,
        } => (
            "key",
            Some(algorithm.as_str()),
            Some(fingerprint.as_str()),
            Some(public_key.as_str()),
            Some(origin.as_str()),
            *has_passphrase,
        ),
    };
    let (route_kind, jump, proxy) = match server.route {
        SshRouteRecord::Direct => ("direct", None, None),
        SshRouteRecord::Jump(via) => ("jump", Some(via.to_string()), None),
        SshRouteRecord::Proxy(proxy) => ("proxy", None, Some(proxy.to_string())),
    };
    conn.execute(
        sql,
        params![
            server.id.to_string(),
            server.name,
            server.host,
            server.port,
            server.user,
            auth_kind,
            algorithm,
            fingerprint,
            public_key,
            origin,
            has_passphrase,
            route_kind,
            jump,
            proxy,
            server.host_key,
            server.note,
            millis(server.created_at),
            millis(server.updated_at),
        ],
    )?;
    Ok(())
}

fn insert_access(
    conn: &Connection,
    id: SshServerId,
    accounts: &[InstanceId],
) -> Result<(), StoreError> {
    for account in accounts {
        if !exists(conn, "instances", &account.to_string())? {
            return Err(StoreError::NotFound {
                what: "account",
                id: account.to_string(),
            });
        }
        conn.execute(
            "INSERT INTO ssh_server_access (server_id, instance_id) VALUES (?1, ?2) \
             ON CONFLICT DO NOTHING",
            params![id.to_string(), account.to_string()],
        )?;
    }
    Ok(())
}

fn require_server(conn: &Connection, id: SshServerId) -> Result<(), StoreError> {
    if exists(conn, "ssh_servers", &id.to_string())? {
        Ok(())
    } else {
        Err(not_found(id))
    }
}

fn require_route(conn: &Connection, route: SshRouteRecord) -> Result<(), StoreError> {
    match route {
        SshRouteRecord::Direct => Ok(()),
        SshRouteRecord::Jump(via) => require_server(conn, via),
        SshRouteRecord::Proxy(proxy) if exists(conn, "proxies", &proxy.to_string())? => Ok(()),
        SshRouteRecord::Proxy(proxy) => Err(StoreError::NotFound {
            what: "proxy",
            id: proxy.to_string(),
        }),
    }
}

fn require_free_name(conn: &Connection, name: &str, except: SshServerId) -> Result<(), StoreError> {
    let owner = conn
        .query_row(
            "SELECT id FROM ssh_servers WHERE name = ?1",
            [name],
            |row| parsed(row, "id", str::parse::<SshServerId>),
        )
        .optional()?;
    match owner {
        Some(owner) if owner != except => Err(StoreError::NameTaken(name.to_owned())),
        _ => Ok(()),
    }
}

/// `table` is one of this module's constants, never input.
fn exists(conn: &Connection, table: &'static str, id: &str) -> Result<bool, StoreError> {
    Ok(conn.query_row(
        &format!("SELECT EXISTS(SELECT 1 FROM {table} WHERE id = ?1)"),
        [id],
        |row| row.get(0),
    )?)
}

fn not_found(id: SshServerId) -> StoreError {
    StoreError::NotFound {
        what: "SSH server",
        id: id.to_string(),
    }
}

fn server_from_row(row: &Row<'_>) -> rusqlite::Result<SshServerRecord> {
    Ok(SshServerRecord {
        id: parsed(row, "id", str::parse::<SshServerId>)?,
        name: row.get("name")?,
        host: row.get("host")?,
        port: row.get("port")?,
        user: row.get("user")?,
        auth: auth_from_row(row)?,
        route: route_from_row(row)?,
        host_key: row.get("host_key")?,
        note: row.get("note")?,
        created_at: timestamp(row, "created_at")?,
        updated_at: timestamp(row, "updated_at")?,
    })
}

fn auth_from_row(row: &Row<'_>) -> rusqlite::Result<SshAuthRecord> {
    let kind: String = row.get("auth_kind")?;
    match kind.as_str() {
        "password" => Ok(SshAuthRecord::Password),
        "key" => Ok(SshAuthRecord::Key {
            algorithm: row.get("key_algorithm")?,
            fingerprint: row.get("key_fingerprint")?,
            public_key: row.get("public_key")?,
            origin: row.get("key_origin")?,
            has_passphrase: row.get("key_has_passphrase")?,
        }),
        _ => converted(row, "auth_kind", |kind: String| Err(Unexpected(kind))),
    }
}

fn route_from_row(row: &Row<'_>) -> rusqlite::Result<SshRouteRecord> {
    let kind: String = row.get("route_kind")?;
    match kind.as_str() {
        "direct" => Ok(SshRouteRecord::Direct),
        "jump" => Ok(SshRouteRecord::Jump(parsed(
            row,
            "jump_server_id",
            str::parse::<SshServerId>,
        )?)),
        "proxy" => Ok(SshRouteRecord::Proxy(parsed(
            row,
            "proxy_id",
            str::parse::<ProxyId>,
        )?)),
        _ => converted(row, "route_kind", |kind: String| Err(Unexpected(kind))),
    }
}

#[cfg(test)]
#[path = "ssh_servers_tests.rs"]
mod tests;
