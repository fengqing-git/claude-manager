use cm_model::{BrowserLocalServiceTarget, InstanceId};
use rusqlite::params;

use crate::convert::parsed;
use crate::{Store, StoreError};

pub const MAX_BROWSER_LOCAL_SERVICES: u32 = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrowserLocalServiceRecord {
    pub instance: InstanceId,
    pub target: BrowserLocalServiceTarget,
    pub port: u16,
    pub enabled: bool,
}

impl Store {
    pub fn browser_local_services(
        &self,
        instance: InstanceId,
    ) -> Result<Vec<BrowserLocalServiceRecord>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT instance_id, target, port, enabled FROM browser_local_services \
             WHERE instance_id = ?1 ORDER BY target, port",
        )?;
        Ok(statement
            .query_map([instance.to_string()], |row| {
                Ok(BrowserLocalServiceRecord {
                    instance: parsed(row, "instance_id", str::parse::<InstanceId>)?,
                    target: parsed(row, "target", str::parse::<BrowserLocalServiceTarget>)?,
                    port: row.get(2)?,
                    enabled: row.get(3)?,
                })
            })?
            .collect::<Result<_, _>>()?)
    }

    pub fn set_browser_local_service(
        &mut self,
        record: &BrowserLocalServiceRecord,
    ) -> Result<(), StoreError> {
        let transaction = self.conn.transaction()?;
        let has_capacity: bool = transaction.query_row(
            "SELECT EXISTS(SELECT 1 FROM browser_local_services \
             WHERE instance_id = ?1 AND target = ?2 AND port = ?3) \
             OR (SELECT count(*) FROM browser_local_services) < ?4",
            params![
                record.instance.to_string(),
                record.target.as_str(),
                record.port,
                MAX_BROWSER_LOCAL_SERVICES
            ],
            |row| row.get(0),
        )?;
        if !has_capacity {
            return Err(StoreError::BrowserLocalServiceLimit);
        }
        transaction.execute(
            "INSERT INTO browser_local_services (instance_id, target, port, enabled) \
             VALUES (?1, ?2, ?3, ?4) ON CONFLICT(instance_id, target, port) \
             DO UPDATE SET enabled = excluded.enabled",
            params![
                record.instance.to_string(),
                record.target.as_str(),
                record.port,
                record.enabled
            ],
        )?;
        transaction.commit()?;
        Ok(())
    }

    pub fn remove_browser_local_service(
        &mut self,
        instance: InstanceId,
        target: BrowserLocalServiceTarget,
        port: u16,
    ) -> Result<(), StoreError> {
        self.conn.execute(
            "DELETE FROM browser_local_services WHERE instance_id = ?1 AND target = ?2 AND port = ?3",
            params![instance.to_string(), target.as_str(), port],
        )?;
        Ok(())
    }
}
