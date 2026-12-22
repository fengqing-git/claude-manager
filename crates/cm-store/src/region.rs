//! How an account's time zone and language go with where its proxy exits (`docs/proxies.md`):
//! what its owner said about it, and which proxy confirmed the time zone.

use std::collections::BTreeSet;

use cm_model::{Instance, InstanceId, ProxyId, Timezone};
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::Store;
use crate::convert::parsed;
use crate::error::StoreError;
use crate::instances::{self, COLUMNS, instance_from_row, not_found};

/// How an account's time zone and language go with its proxy (`instances.region_follow`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum RegionFollow {
    /// Nobody said, and nothing was assumed yet.
    #[default]
    Undecided,
    /// The time zone follows, since nobody said otherwise; the language stays.
    Timezone,
    /// The person lets both follow.
    Both,
    /// The person chose them.
    Own,
}

impl RegionFollow {
    /// As [`Instance::follow_proxy_region`] tells it: the person's choice, never what was only
    /// assumed.
    pub fn shown(self) -> Option<bool> {
        match self {
            Self::Undecided | Self::Timezone => None,
            Self::Both => Some(true),
            Self::Own => Some(false),
        }
    }

    /// The person's choice as [`Instance::follow_proxy_region`] tells it.
    pub fn said(shown: Option<bool>) -> Self {
        match shown {
            None => Self::Undecided,
            Some(true) => Self::Both,
            Some(false) => Self::Own,
        }
    }

    pub(crate) fn as_str(self) -> Option<&'static str> {
        match self {
            Self::Undecided => None,
            Self::Timezone => Some("timezone"),
            Self::Both => Some("both"),
            Self::Own => Some("own"),
        }
    }

    fn read(text: Option<&str>) -> Self {
        match text {
            Some("timezone") => Self::Timezone,
            Some("both") => Self::Both,
            Some("own") => Self::Own,
            _ => Self::Undecided,
        }
    }
}

/// What the store keeps of how an account goes with its proxy.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Region {
    pub follow: RegionFollow,
    /// The proxy whose exit the time zone was confirmed by; counts only while the account has it.
    pub confirmed_by: Option<ProxyId>,
    /// The time zone from before following was assumed, for an owner who later says it was chosen.
    pub before: Option<Timezone>,
}

impl Region {
    /// From an account's row. A value that can't be read counts as not there rather than
    /// failing the whole account.
    pub(crate) fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        let text = |column: &str| row.get::<_, Option<String>>(column);
        Ok(Self {
            follow: RegionFollow::read(text("region_follow")?.as_deref()),
            confirmed_by: text("region_proxy_id")?.and_then(|id| id.parse().ok()),
            before: text("region_before")?.and_then(|zone| Timezone::parse(&zone).ok()),
        })
    }

    /// [`Instance::is_timezone_settled`] of an account that has `proxy`.
    pub(crate) fn settles(&self, proxy: Option<ProxyId>) -> bool {
        self.follow == RegionFollow::Own
            || (self.confirmed_by.is_some() && self.confirmed_by == proxy)
    }
}

impl Store {
    /// An account and how it goes with its proxy.
    pub fn region(&self, id: InstanceId) -> Result<Option<(Instance, Region)>, StoreError> {
        find(&self.conn, id)
    }

    /// [`Store::region`] of every account, in display order.
    pub fn regions(&self) -> Result<Vec<(Instance, Region)>, StoreError> {
        let mut statement = self.conn.prepare(&format!(
            "SELECT {COLUMNS} FROM instances ORDER BY sort_order, slot"
        ))?;
        let regions = statement
            .query_map([], with_region)?
            .collect::<Result<_, _>>()?;
        Ok(regions)
    }

    /// Saves the account as [`Store::update_instance`] does, and its region with it, in one
    /// transaction. Returns the account as it is now, with what `region` makes of it. A proxy
    /// that is gone confirms nothing.
    pub fn update_with_region(
        &mut self,
        instance: &Instance,
        region: &Region,
    ) -> Result<Instance, StoreError> {
        let tx = self.conn.transaction()?;
        instances::update(&tx, instance)?;
        tx.execute(
            "UPDATE instances SET region_follow = ?2, \
             region_proxy_id = (SELECT id FROM proxies WHERE id = ?3), region_before = ?4 \
             WHERE id = ?1",
            params![
                instance.id.to_string(),
                region.follow.as_str(),
                region.confirmed_by.map(|proxy| proxy.to_string()),
                region.before.as_ref().map(Timezone::as_str),
            ],
        )?;
        let (saved, _) = find(&tx, instance.id)?.ok_or_else(|| not_found(instance.id))?;
        tx.commit()?;
        Ok(saved)
    }

    /// The way to `proxies` changed, and so did the way to every proxy that goes through one of
    /// them: forgets the time zones they confirmed. Returns the accounts whose time zone was
    /// settled by that and no longer is.
    pub fn forget_confirmed(
        &mut self,
        proxies: &BTreeSet<ProxyId>,
    ) -> Result<Vec<InstanceId>, StoreError> {
        let tx = self.conn.transaction()?;
        let unsettled = forget_confirmed(&tx, proxies.iter().copied())?;
        tx.commit()?;
        Ok(unsettled)
    }
}

/// [`Store::forget_confirmed`] as a part of a larger change.
pub(crate) fn forget_confirmed(
    conn: &Connection,
    proxies: impl IntoIterator<Item = ProxyId>,
) -> Result<Vec<InstanceId>, StoreError> {
    let mut confirmed = conn.prepare(
        "WITH RECURSIVE changed(id) AS (\
           VALUES (?1) \
           UNION \
           SELECT proxies.id FROM proxies JOIN changed ON proxies.front_id = changed.id) \
         SELECT id, proxy_id IS region_proxy_id AND region_follow IS NOT 'own' AS was_settled \
         FROM instances WHERE region_proxy_id IN (SELECT id FROM changed) \
         ORDER BY sort_order, slot",
    )?;
    let mut unsettled = Vec::new();
    for proxy in proxies {
        let accounts: Vec<(InstanceId, bool)> = confirmed
            .query_map([proxy.to_string()], |row| {
                Ok((
                    parsed(row, "id", str::parse::<InstanceId>)?,
                    row.get("was_settled")?,
                ))
            })?
            .collect::<Result<_, _>>()?;
        for (id, was_settled) in accounts {
            conn.execute(
                "UPDATE instances SET region_proxy_id = NULL WHERE id = ?1",
                [id.to_string()],
            )?;
            if was_settled {
                unsettled.push(id);
            }
        }
    }
    Ok(unsettled)
}

fn find(conn: &Connection, id: InstanceId) -> Result<Option<(Instance, Region)>, StoreError> {
    let found = conn
        .query_row(
            &format!("SELECT {COLUMNS} FROM instances WHERE id = ?1"),
            [id.to_string()],
            with_region,
        )
        .optional()?;
    Ok(found)
}

fn with_region(row: &Row<'_>) -> rusqlite::Result<(Instance, Region)> {
    Ok((instance_from_row(row)?, Region::from_row(row)?))
}

#[cfg(test)]
#[path = "region_tests.rs"]
mod region_tests;
