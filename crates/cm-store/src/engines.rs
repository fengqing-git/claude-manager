//! Whose sign-in Claude Code works with (`docs/engines.md`): what was last read of each account's
//! sign-ins, and the engine a conversation chose for itself.

use std::collections::HashMap;

use cm_model::InstanceId;
use rusqlite::{OptionalExtension, params};

use crate::Store;
use crate::convert::parsed;
use crate::error::StoreError;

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
