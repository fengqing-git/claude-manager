//! What each account's Claude Code last said it offers (`docs/engines.md`), as the JSON it was
//! saved with, for its own place (`cli`) and its second place (`desktop`).

use cm_model::InstanceId;
use rusqlite::params;

use crate::Store;
use crate::convert::parsed;
use crate::error::StoreError;

impl Store {
    pub fn claude_models(&self) -> Result<Vec<(InstanceId, String, String)>, StoreError> {
        let mut statement = self
            .conn
            .prepare("SELECT instance_id, engine, seen FROM claude_models")?;
        let found = statement
            .query_map([], |row| {
                Ok((
                    parsed(row, "instance_id", str::parse::<InstanceId>)?,
                    row.get("engine")?,
                    row.get("seen")?,
                ))
            })?
            .collect::<Result<_, _>>()?;
        Ok(found)
    }

    /// Nothing for an account that is gone.
    pub fn save_claude_models(
        &mut self,
        instance: InstanceId,
        engine: &str,
        seen: &str,
    ) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO claude_models (instance_id, engine, seen) \
             SELECT ?1, ?2, ?3 WHERE EXISTS (SELECT 1 FROM instances WHERE id = ?1) \
             ON CONFLICT(instance_id, engine) DO UPDATE SET seen = excluded.seen",
            params![instance.to_string(), engine, seen],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engines::tests::account;

    #[test]
    fn each_place_keeps_its_own_and_they_go_with_the_account() {
        let mut store = Store::open_in_memory().unwrap();
        let id = account(&mut store).id;
        store.save_claude_models(id, "cli", "{}").unwrap();
        store
            .save_claude_models(id, "cli", r#"{"rows":[]}"#)
            .unwrap();
        store.save_claude_models(id, "desktop", "{}").unwrap();
        let mut kept = store.claude_models().unwrap();
        kept.sort_by(|one, other| one.1.cmp(&other.1));
        assert_eq!(
            kept,
            [
                (id, "cli".to_owned(), r#"{"rows":[]}"#.to_owned()),
                (id, "desktop".to_owned(), "{}".to_owned())
            ]
        );
        assert!(store.save_claude_models(id, "phone", "{}").is_err());

        store.delete_instance(id, false).unwrap();
        assert!(store.claude_models().unwrap().is_empty());
        store.save_claude_models(id, "cli", "{}").unwrap();
        assert!(
            store.claude_models().unwrap().is_empty(),
            "nothing for an account that is gone"
        );
    }
}
