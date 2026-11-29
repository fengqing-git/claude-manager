//! Persisted listeners; no runtime state is saved.

use crate::convert::parsed;
use crate::{Store, StoreError};
use cm_model::InstanceId;
use rusqlite::params;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortForwardRecord {
    pub id: String,
    pub instance: InstanceId,
    pub bind_address: String,
    pub host_port: u16,
    pub guest_port: u16,
    pub enabled: bool,
}

impl Store {
    pub fn port_forwards(&self) -> Result<Vec<PortForwardRecord>, StoreError> {
        let mut stmt = self.conn.prepare("SELECT id, instance_id, bind_address, host_port, guest_port, enabled FROM port_forwards ORDER BY bind_address, host_port")?;
        Ok(stmt
            .query_map([], |row| {
                Ok(PortForwardRecord {
                    id: row.get(0)?,
                    instance: parsed(row, "instance_id", str::parse::<InstanceId>)?,
                    bind_address: row.get(2)?,
                    host_port: row.get(3)?,
                    guest_port: row.get(4)?,
                    enabled: row.get(5)?,
                })
            })?
            .collect::<Result<_, _>>()?)
    }

    pub fn save_port_forward(&mut self, rule: &PortForwardRecord) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        save(&tx, rule)?;
        tx.commit()?;
        Ok(())
    }

    pub fn remove_port_forward(&mut self, id: &str) -> Result<(), StoreError> {
        self.conn
            .execute("DELETE FROM port_forwards WHERE id=?1", [id])?;
        Ok(())
    }
}

pub(crate) fn save(
    conn: &rusqlite::Connection,
    rule: &PortForwardRecord,
) -> Result<(), StoreError> {
    let allowed: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM port_forwards WHERE id = ?1) OR (SELECT count(*) FROM port_forwards) < 64",
        [&rule.id], |row| row.get(0))?;
    if !allowed {
        return Err(StoreError::PortForwardLimit);
    }
    conn.execute("INSERT INTO port_forwards (id, instance_id, bind_address, host_port, guest_port, enabled) VALUES (?1, ?2, ?3, ?4, ?5, ?6) ON CONFLICT(id) DO UPDATE SET bind_address=excluded.bind_address, host_port=excluded.host_port, guest_port=excluded.guest_port, enabled=excluded.enabled",
            params![rule.id, rule.instance.to_string(), rule.bind_address, rule.host_port, rule.guest_port, rule.enabled])?;
    Ok(())
}
