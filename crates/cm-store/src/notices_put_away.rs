//! Which of the app's own notices the person put away, kept across starts of the daemon as JSON
//! it writes: ids of conversations' cards and of the crew's items, never a word of them.

use rusqlite::OptionalExtension;

use crate::Store;
use crate::error::StoreError;

/// In `crew_meta`, whose values are the daemon's own.
const KEY: &str = "notices_put_away";

impl Store {
    pub fn keep_notices_put_away(&mut self, kept: &str) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO crew_meta (key, value) VALUES (?1, ?2) \
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [KEY, kept],
        )?;
        Ok(())
    }

    pub fn notices_put_away(&self) -> Result<Option<String>, StoreError> {
        Ok(self
            .conn
            .query_row("SELECT value FROM crew_meta WHERE key = ?1", [KEY], |row| {
                row.get(0)
            })
            .optional()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_latest() {
        let mut store = Store::open_in_memory().unwrap();
        assert_eq!(store.notices_put_away().unwrap(), None);
        store.keep_notices_put_away("{}").unwrap();
        store.keep_notices_put_away(r#"{"a":1}"#).unwrap();
        assert_eq!(
            store.notices_put_away().unwrap().as_deref(),
            Some(r#"{"a":1}"#)
        );
    }
}
