//! Sanitized, last-observed MCP metadata. The authoritative settings stay inside Linux.

use cm_model::InstanceId;
use jiff::Timestamp;
use rusqlite::params;

use crate::Store;
use crate::convert::{millis, parsed, timestamp};
use crate::error::StoreError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VmMcpCatalog {
    pub instance: InstanceId,
    pub snapshot: String,
    pub observed_at: Timestamp,
}

impl Store {
    pub fn vm_mcp_catalogs(&self) -> Result<Vec<VmMcpCatalog>, StoreError> {
        let mut query = self.conn.prepare(
            "SELECT instance_id, snapshot, observed_at FROM vm_mcp_catalog ORDER BY instance_id",
        )?;
        Ok(query
            .query_map([], |row| {
                Ok(VmMcpCatalog {
                    instance: parsed(row, "instance_id", str::parse::<InstanceId>)?,
                    snapshot: row.get("snapshot")?,
                    observed_at: timestamp(row, "observed_at")?,
                })
            })?
            .collect::<Result<_, _>>()?)
    }

    pub fn save_vm_mcp_catalog(&mut self, catalog: &VmMcpCatalog) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO vm_mcp_catalog (instance_id, snapshot, observed_at) \
             SELECT ?1, ?2, ?3 WHERE EXISTS (SELECT 1 FROM instances WHERE id = ?1) \
             ON CONFLICT(instance_id) DO UPDATE \
             SET snapshot = excluded.snapshot, observed_at = excluded.observed_at \
             WHERE vm_mcp_catalog.snapshot != excluded.snapshot",
            params![
                catalog.instance.to_string(),
                catalog.snapshot,
                millis(catalog.observed_at)
            ],
        )?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "vm_mcp_tests.rs"]
mod tests;
