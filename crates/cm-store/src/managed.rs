//! Hidden proxies, which the company manages, and accounts the company delivered
//! (`docs/data-model.md`). A hidden proxy's row holds a placeholder address; the real one lives
//! in the secret store.

use std::collections::BTreeSet;
use std::num::NonZeroU16;

use cm_model::{Host, InstanceId, Proxy, ProxyId};
use jiff::Timestamp;
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::convert::{converted, millis, parsed, timestamp};
use crate::error::StoreError;
use crate::proxies::{COLUMNS, proxy_from_row};
use crate::{StagedRestore, Store};

/// The address a hidden proxy's row holds instead of its own; it never resolves.
pub const HIDDEN_PROXY_HOST: &str = "hidden.invalid";
pub const HIDDEN_PROXY_PORT: u16 = NonZeroU16::MIN.get();

/// The placeholder address for a hidden proxy's row.
pub fn hidden_proxy_address() -> (Host, NonZeroU16) {
    (Host::Domain(HIDDEN_PROXY_HOST.to_owned()), NonZeroU16::MIN)
}

/// An account imported from a company delivery.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManagedAccountRecord {
    pub instance: InstanceId,
    /// The delivery's id on the server.
    pub delivery_id: String,
    /// The delivery's proxy revision last applied (0: the copy's own proxy); Apps since the
    /// mailbox list took over no longer apply them.
    pub proxy_revision: u64,
    /// The last revision the server was told about.
    pub acknowledged_revision: u64,
    /// The server was told the import worked.
    pub is_reported: bool,
    pub created_at: Timestamp,
}

const MANAGED_COLUMNS: &str =
    "instance_id, delivery_id, proxy_revision, acknowledged_revision, reported, created_at";

impl Store {
    /// A proxy, hidden or not, and whether it is hidden. Only for code that connects through
    /// it or copies it; everything shown to people uses [`Store::proxy`].
    pub fn any_proxy(&self, id: ProxyId) -> Result<Option<(Proxy, bool)>, StoreError> {
        Ok(self
            .conn
            .query_row(
                &format!("SELECT {COLUMNS}, hidden FROM proxies WHERE id = ?1"),
                [id.to_string()],
                |row| Ok((proxy_from_row(row)?, row.get::<_, bool>("hidden")?)),
            )
            .optional()?)
    }

    pub fn hidden_proxies(&self) -> Result<BTreeSet<ProxyId>, StoreError> {
        let mut statement = self
            .conn
            .prepare("SELECT id FROM proxies WHERE hidden = 1")?;
        let ids = statement
            .query_map([], |row| parsed(row, "id", str::parse::<ProxyId>))?
            .collect::<Result<_, _>>()?;
        Ok(ids)
    }

    pub fn is_proxy_hidden(&self, id: ProxyId) -> Result<bool, StoreError> {
        is_hidden(&self.conn, id)
    }

    pub fn managed_accounts(&self) -> Result<Vec<ManagedAccountRecord>, StoreError> {
        let mut statement = self.conn.prepare(&format!(
            "SELECT {MANAGED_COLUMNS} FROM managed_accounts ORDER BY created_at, instance_id"
        ))?;
        let records = statement
            .query_map([], managed_from_row)?
            .collect::<Result<_, _>>()?;
        Ok(records)
    }

    pub fn managed_account_for_delivery(
        &self,
        delivery_id: &str,
    ) -> Result<Option<ManagedAccountRecord>, StoreError> {
        Ok(self
            .conn
            .query_row(
                &format!("SELECT {MANAGED_COLUMNS} FROM managed_accounts WHERE delivery_id = ?1"),
                [delivery_id],
                managed_from_row,
            )
            .optional()?)
    }

    /// The server now knows the delivered account was imported.
    pub fn set_delivery_reported(&mut self, instance: InstanceId) -> Result<(), StoreError> {
        self.conn.execute(
            "UPDATE managed_accounts SET reported = 1 WHERE instance_id = ?1",
            [instance.to_string()],
        )?;
        Ok(())
    }

    /// The server was told about `revision`.
    pub fn set_acknowledged_revision(
        &mut self,
        instance: InstanceId,
        revision: u64,
    ) -> Result<(), StoreError> {
        self.conn.execute(
            "UPDATE managed_accounts SET acknowledged_revision = ?2 \
             WHERE instance_id = ?1 AND proxy_revision >= ?2",
            params![instance.to_string(), to_sql(revision)?],
        )?;
        Ok(())
    }
}

impl StagedRestore<'_> {
    /// Hides a proxy just written with the placeholder address, before committing.
    pub fn hide_proxy(&mut self, id: ProxyId) -> Result<(), StoreError> {
        hide(&self.tx, id)
    }

    /// Records that the account came from the company's delivery `delivery_id`.
    pub fn manage_account(
        &mut self,
        instance: InstanceId,
        delivery_id: &str,
        now: Timestamp,
    ) -> Result<(), StoreError> {
        self.tx.execute(
            "INSERT INTO managed_accounts (instance_id, delivery_id, created_at) \
             VALUES (?1, ?2, ?3)",
            params![instance.to_string(), delivery_id, millis(now)],
        )?;
        Ok(())
    }
}

pub(crate) fn is_hidden(conn: &Connection, id: ProxyId) -> Result<bool, StoreError> {
    Ok(conn
        .query_row(
            "SELECT hidden FROM proxies WHERE id = ?1",
            [id.to_string()],
            |row| row.get::<_, bool>(0),
        )
        .optional()?
        .unwrap_or(false))
}

pub(crate) fn hide(conn: &Connection, id: ProxyId) -> Result<(), StoreError> {
    let changed = conn.execute(
        "UPDATE proxies SET hidden = 1 WHERE id = ?1 AND host = ?2 AND port = ?3 \
         AND protocol = 'socks5' AND detail IS NULL",
        params![id.to_string(), HIDDEN_PROXY_HOST, HIDDEN_PROXY_PORT],
    )?;
    if changed != 1 {
        return Err(StoreError::Corrupt(
            "a hidden proxy must hold the placeholder address and say nothing of its protocol",
        ));
    }
    Ok(())
}

fn to_sql(revision: u64) -> Result<i64, StoreError> {
    i64::try_from(revision).map_err(|_| StoreError::Corrupt("proxy revision"))
}

fn managed_from_row(row: &Row<'_>) -> rusqlite::Result<ManagedAccountRecord> {
    Ok(ManagedAccountRecord {
        instance: parsed(row, "instance_id", str::parse::<InstanceId>)?,
        delivery_id: row.get("delivery_id")?,
        proxy_revision: converted(row, "proxy_revision", |value: i64| u64::try_from(value))?,
        acknowledged_revision: converted(row, "acknowledged_revision", |value: i64| {
            u64::try_from(value)
        })?,
        is_reported: row.get("reported")?,
        created_at: timestamp(row, "created_at")?,
    })
}
