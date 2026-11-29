use cm_model::BrowserKeyId;

use crate::{Store, StoreError};

impl Store {
    /// A bounded batch whose keys cannot be assigned to another account while queued.
    pub fn pending_browser_key_cleanup(&self) -> Result<Vec<BrowserKeyId>, StoreError> {
        self.pending_browser_key_cleanup_after(None)
    }

    pub fn pending_browser_key_cleanup_after(
        &self,
        after: Option<BrowserKeyId>,
    ) -> Result<Vec<BrowserKeyId>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT key_id FROM browser_key_cleanup \
             WHERE NOT EXISTS(SELECT 1 FROM browser_identities WHERE encryption_key_id = key_id) \
             AND (?1 IS NULL OR key_id > ?1) \
             ORDER BY key_id LIMIT 32",
        )?;
        statement
            .query_map([after.map(|id| id.to_string())], |row| {
                crate::convert::parsed(row, "key_id", str::parse)
            })?
            .collect::<Result<Vec<_>, rusqlite::Error>>()
            .map_err(Into::into)
    }

    /// Called only after the secret store confirmed deletion or absence.
    pub fn complete_browser_key_cleanup(&mut self, id: BrowserKeyId) -> Result<bool, StoreError> {
        let deleted = self.conn.execute(
            "DELETE FROM browser_key_cleanup WHERE key_id = ?1 \
             AND NOT EXISTS(SELECT 1 FROM browser_identities WHERE encryption_key_id = ?1)",
            [id.to_string()],
        )?;
        Ok(deleted == 1)
    }
}

#[cfg(test)]
mod tests;
