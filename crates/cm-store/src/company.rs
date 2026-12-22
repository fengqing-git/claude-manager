//! Accounts whose proxy the company manages (`company_proxies`, `docs/data-model.md`): their
//! Linux was signed in to a Claude seat on the monitoring list. The mark stays when monitoring
//! stops. Their proxy, once the company's or copied from the user's, is hidden.

use std::collections::BTreeSet;

use cm_model::{InstanceId, Proxy, ProxyId};
use jiff::Timestamp;
use rusqlite::{Connection, OptionalExtension, params};

use crate::Store;
use crate::convert::{converted, millis, parsed};
use crate::error::StoreError;

/// The company's proxy revision last put in place for an account, and the seat it counts for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompanyRevision {
    /// Lowercase hex SHA-256 of the seat's address.
    pub seat: String,
    pub revision: u64,
}

impl Store {
    pub fn company_managed(&self) -> Result<BTreeSet<InstanceId>, StoreError> {
        let mut statement = self
            .conn
            .prepare("SELECT instance_id FROM company_proxies")?;
        let ids = statement
            .query_map([], |row| {
                parsed(row, "instance_id", str::parse::<InstanceId>)
            })?
            .collect::<Result<_, _>>()?;
        Ok(ids)
    }

    pub fn is_company_managed(&self, instance: InstanceId) -> Result<bool, StoreError> {
        is_managed(&self.conn, instance)
    }

    /// `None` until the company put a proxy in place for the account.
    pub fn company_revision(
        &self,
        instance: InstanceId,
    ) -> Result<Option<CompanyRevision>, StoreError> {
        let found = self
            .conn
            .query_row(
                "SELECT seat, proxy_revision FROM company_proxies \
                 WHERE instance_id = ?1 AND seat IS NOT NULL",
                [instance.to_string()],
                |row| {
                    Ok(CompanyRevision {
                        seat: row.get("seat")?,
                        revision: converted(row, "proxy_revision", |value: i64| {
                            u64::try_from(value)
                        })?,
                    })
                },
            )
            .optional()?;
        Ok(found)
    }

    /// Marks the account company-managed; whether it wasn't before. With `copy` (a row holding
    /// the hidden placeholder address), the account switches from the visible proxy it uses to
    /// that new one, hidden at once, in the same transaction.
    pub fn manage_company_proxy(
        &mut self,
        instance: InstanceId,
        copy: Option<&Proxy>,
        now: Timestamp,
    ) -> Result<bool, StoreError> {
        let tx = self.conn.transaction()?;
        let current = current_proxy(&tx, instance)?;
        let is_new = mark(&tx, instance, now)?;
        if let Some(copy) = copy {
            let is_visible = match current {
                Some(proxy) => !crate::managed::is_hidden(&tx, proxy)?,
                None => false,
            };
            if !is_visible {
                return Err(StoreError::Corrupt(
                    "only an account on a visible proxy gets a hidden copy of it",
                ));
            }
            switch(&tx, instance, copy)?;
            // The same way out, so the time zone the visible one confirmed still holds.
            tx.execute(
                "UPDATE instances SET region_proxy_id = ?2 WHERE id = ?1 AND region_proxy_id = ?3",
                params![
                    instance.to_string(),
                    copy.id.to_string(),
                    current.map(|proxy| proxy.to_string()),
                ],
            )?;
        }
        tx.commit()?;
        Ok(is_new)
    }

    /// The company's `revision` for `seat` is now in the secret of the account's hidden proxy
    /// `proxy`, whose credentials it may have changed.
    pub fn record_company_proxy(
        &mut self,
        instance: InstanceId,
        proxy: ProxyId,
        has_credentials: bool,
        revision: &CompanyRevision,
        now: Timestamp,
    ) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        let changed = tx.execute(
            "UPDATE proxies SET has_credentials = ?2, updated_at = ?3 \
             WHERE id = ?1 AND hidden = 1 AND id = (SELECT proxy_id FROM instances WHERE id = ?4)",
            params![
                proxy.to_string(),
                has_credentials,
                millis(now),
                instance.to_string()
            ],
        )?;
        if changed != 1 {
            return Err(StoreError::NotFound {
                what: "hidden proxy",
                id: proxy.to_string(),
            });
        }
        mark(&tx, instance, now)?;
        set_revision(&tx, instance, revision)?;
        tx.commit()?;
        Ok(())
    }

    /// The account, which has no hidden proxy, takes the company's new hidden `proxy` (its row
    /// holds the placeholder address) for `seat`'s `revision`, in place of whatever it used.
    pub fn attach_company_proxy(
        &mut self,
        instance: InstanceId,
        proxy: &Proxy,
        revision: &CompanyRevision,
    ) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        if let Some(current) = current_proxy(&tx, instance)?
            && crate::managed::is_hidden(&tx, current)?
        {
            return Err(StoreError::Corrupt(
                "an account with a hidden proxy keeps it and takes a new secret",
            ));
        }
        mark(&tx, instance, proxy.updated_at)?;
        switch(&tx, instance, proxy)?;
        set_revision(&tx, instance, revision)?;
        tx.commit()?;
        Ok(())
    }
}

fn is_managed(conn: &Connection, instance: InstanceId) -> Result<bool, StoreError> {
    Ok(conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM company_proxies WHERE instance_id = ?1)",
        [instance.to_string()],
        |row| row.get(0),
    )?)
}

/// The account's proxy; `NotFound` without the account.
fn current_proxy(conn: &Connection, instance: InstanceId) -> Result<Option<ProxyId>, StoreError> {
    let current: Option<String> = conn
        .query_row(
            "SELECT proxy_id FROM instances WHERE id = ?1",
            [instance.to_string()],
            |row| row.get(0),
        )
        .optional()?
        .ok_or_else(|| StoreError::NotFound {
            what: "account",
            id: instance.to_string(),
        })?;
    current
        .map(|id| id.parse::<ProxyId>())
        .transpose()
        .map_err(|_| StoreError::Corrupt("instances.proxy_id"))
}

/// Whether the mark is new.
fn mark(conn: &Connection, instance: InstanceId, now: Timestamp) -> Result<bool, StoreError> {
    let inserted = conn.execute(
        "INSERT INTO company_proxies (instance_id, created_at) VALUES (?1, ?2) \
         ON CONFLICT (instance_id) DO NOTHING",
        params![instance.to_string(), millis(now)],
    )?;
    Ok(inserted == 1)
}

/// Writes `proxy` (holding the placeholder address), moves the account onto it and hides it.
fn switch(conn: &Connection, instance: InstanceId, proxy: &Proxy) -> Result<(), StoreError> {
    crate::proxies::upsert(conn, proxy)?;
    conn.execute(
        "UPDATE instances SET proxy_id = ?2, updated_at = ?3 WHERE id = ?1",
        params![
            instance.to_string(),
            proxy.id.to_string(),
            millis(proxy.updated_at)
        ],
    )?;
    crate::managed::hide(conn, proxy.id)
}

fn set_revision(
    conn: &Connection,
    instance: InstanceId,
    revision: &CompanyRevision,
) -> Result<(), StoreError> {
    let number =
        i64::try_from(revision.revision).map_err(|_| StoreError::Corrupt("proxy revision"))?;
    conn.execute(
        "UPDATE company_proxies SET seat = ?2, proxy_revision = ?3 WHERE instance_id = ?1",
        params![instance.to_string(), revision.seat, number],
    )?;
    Ok(())
}
