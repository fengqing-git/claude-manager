//! Whose sign-in Claude Code works with (`docs/engines.md`): what was last read of each account's
//! sign-ins, and the engine a conversation chose for itself.

use std::collections::HashMap;

use cm_model::InstanceId;
use rusqlite::{OptionalExtension, params};

use crate::Store;
use crate::convert::parsed;
use crate::error::StoreError;

/// Whether an account's conversations may use a sign-in of its Claude Desktop, as the app asked
/// (`docs/engines.md`〈登入後的提示〉).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineOfferRecord {
    /// Whose it is, in lower case; `None` while nobody knows.
    pub email: Option<String>,
    /// Put off, and never asked again by itself; else it waits for an answer.
    pub is_declined: bool,
}

impl Store {
    /// Each account's sign-ins as last read, as the JSON it was saved with.
    pub fn engine_sign_ins(&self) -> Result<HashMap<InstanceId, String>, StoreError> {
        let mut statement = self
            .conn
            .prepare("SELECT instance_id, seen FROM engine_sign_ins")?;
        let found = statement
            .query_map([], |row| {
                Ok((
                    parsed(row, "instance_id", str::parse::<InstanceId>)?,
                    row.get("seen")?,
                ))
            })?
            .collect::<Result<_, _>>()?;
        Ok(found)
    }

    /// Nothing for an account that is gone.
    pub fn save_engine_sign_ins(
        &mut self,
        instance: InstanceId,
        seen: &str,
    ) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO engine_sign_ins (instance_id, seen) \
             SELECT ?1, ?2 WHERE EXISTS (SELECT 1 FROM instances WHERE id = ?1) \
             ON CONFLICT(instance_id) DO UPDATE SET seen = excluded.seen",
            params![instance.to_string(), seen],
        )?;
        Ok(())
    }

    /// `cli` or `desktop`; `None` follows the account.
    pub fn conversation_engine(
        &self,
        instance: InstanceId,
        session: &str,
    ) -> Result<Option<String>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT engine FROM conversation_engines \
                 WHERE instance_id = ?1 AND session_id = ?2",
                params![instance.to_string(), session],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// Nothing for an account that is gone.
    pub fn save_conversation_engine(
        &mut self,
        instance: InstanceId,
        session: &str,
        engine: Option<&str>,
    ) -> Result<(), StoreError> {
        match engine {
            Some(engine) => self.conn.execute(
                "INSERT INTO conversation_engines (instance_id, session_id, engine) \
                 SELECT ?1, ?2, ?3 WHERE EXISTS (SELECT 1 FROM instances WHERE id = ?1) \
                 ON CONFLICT(instance_id, session_id) DO UPDATE SET engine = excluded.engine",
                params![instance.to_string(), session, engine],
            )?,
            None => self.conn.execute(
                "DELETE FROM conversation_engines WHERE instance_id = ?1 AND session_id = ?2",
                params![instance.to_string(), session],
            )?,
        };
        Ok(())
    }

    /// The engine the conversation last ran with, when that is known.
    pub fn last_conversation_engine(
        &self,
        instance: InstanceId,
        session: &str,
    ) -> Result<Option<String>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT engine FROM conversation_last_engines \
                 WHERE instance_id = ?1 AND session_id = ?2",
                params![instance.to_string(), session],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// Nothing for an account that is gone.
    pub fn save_last_conversation_engine(
        &mut self,
        instance: InstanceId,
        session: &str,
        engine: &str,
    ) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO conversation_last_engines (instance_id, session_id, engine) \
             SELECT ?1, ?2, ?3 WHERE EXISTS (SELECT 1 FROM instances WHERE id = ?1) \
             ON CONFLICT(instance_id, session_id) DO UPDATE SET engine = excluded.engine",
            params![instance.to_string(), session, engine],
        )?;
        Ok(())
    }

    /// What is kept of a conversation's engines goes with it, under every account that ran it:
    /// accounts may share their conversations.
    pub fn forget_conversation_engines(&mut self, session: &str) -> Result<(), StoreError> {
        for table in ["conversation_engines", "conversation_last_engines"] {
            self.conn.execute(
                &format!("DELETE FROM {table} WHERE session_id = ?1"),
                [session],
            )?;
        }
        Ok(())
    }

    /// Each account with a sign-in nobody has verified yet, and whom it is to be.
    pub fn unverified_engines(&self) -> Result<HashMap<InstanceId, String>, StoreError> {
        let mut statement = self
            .conn
            .prepare("SELECT instance_id, email FROM engine_unverified")?;
        let found = statement
            .query_map([], |row| {
                Ok((
                    parsed(row, "instance_id", str::parse::<InstanceId>)?,
                    row.get("email")?,
                ))
            })?
            .collect::<Result<_, _>>()?;
        Ok(found)
    }

    /// What was asked about the sign-ins of each account's Claude Desktop.
    pub fn engine_offers(&self) -> Result<HashMap<InstanceId, Vec<EngineOfferRecord>>, StoreError> {
        let mut statement = self
            .conn
            .prepare("SELECT instance_id, email, is_declined FROM engine_offers ORDER BY email")?;
        let rows = statement.query_map([], |row| {
            let email: String = row.get("email")?;
            let offer = EngineOfferRecord {
                email: (!email.is_empty()).then_some(email),
                is_declined: row.get("is_declined")?,
            };
            Ok((parsed(row, "instance_id", str::parse::<InstanceId>)?, offer))
        })?;
        let mut found: HashMap<InstanceId, Vec<EngineOfferRecord>> = HashMap::new();
        for row in rows {
            let (instance, offer) = row?;
            found.entry(instance).or_default().push(offer);
        }
        Ok(found)
    }

    /// All of an account's, in place of what was kept; nothing for an account that is gone.
    pub fn save_engine_offers(
        &mut self,
        instance: InstanceId,
        offers: &[EngineOfferRecord],
    ) -> Result<(), StoreError> {
        let transaction = self.conn.transaction()?;
        transaction.execute(
            "DELETE FROM engine_offers WHERE instance_id = ?1",
            [instance.to_string()],
        )?;
        for offer in offers {
            transaction.execute(
                "INSERT INTO engine_offers (instance_id, email, is_declined) \
                 SELECT ?1, ?2, ?3 WHERE EXISTS (SELECT 1 FROM instances WHERE id = ?1)",
                params![
                    instance.to_string(),
                    offer.email.as_deref().unwrap_or_default(),
                    offer.is_declined
                ],
            )?;
        }
        transaction.commit()?;
        Ok(())
    }

    /// `None` once it is verified; nothing for an account that is gone.
    pub fn save_unverified_engine(
        &mut self,
        instance: InstanceId,
        email: Option<&str>,
    ) -> Result<(), StoreError> {
        match email {
            Some(email) => self.conn.execute(
                "INSERT INTO engine_unverified (instance_id, email) \
                 SELECT ?1, ?2 WHERE EXISTS (SELECT 1 FROM instances WHERE id = ?1) \
                 ON CONFLICT(instance_id) DO UPDATE SET email = excluded.email",
                params![instance.to_string(), email],
            )?,
            None => self.conn.execute(
                "DELETE FROM engine_unverified WHERE instance_id = ?1",
                [instance.to_string()],
            )?,
        };
        Ok(())
    }
}

#[cfg(test)]
#[path = "engines_tests.rs"]
pub(crate) mod tests;
