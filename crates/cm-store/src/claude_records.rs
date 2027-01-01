//! What the app keeps of an account's Claude beside Claude Code's own files. It goes with those,
//! when the person deletes them as they take Claude out of the account.

use cm_model::InstanceId;

use crate::Store;
use crate::conversation_index::forget_links;
use crate::error::StoreError;

/// By the conversation, under each account that ran it.
const OF_CONVERSATIONS: [&str; 4] = [
    "conversation_copies",
    "conversation_labels",
    "conversation_engines",
    "conversation_last_engines",
];

impl Store {
    /// Forgets who the account's Claude was signed in as and what it had used, and all that is
    /// kept of `sessions`, conversations of the account that are gone: titles, pins, engines, the
    /// links to others and what each goes on from.
    pub fn forget_claude(
        &mut self,
        instance: InstanceId,
        sessions: &[String],
    ) -> Result<(), StoreError> {
        let account = instance.to_string();
        let tx = self.conn.transaction()?;
        for table in ["engine_sign_ins", "team_quota"] {
            tx.execute(
                &format!("DELETE FROM {table} WHERE instance_id = ?1"),
                [&account],
            )?;
        }
        for session in sessions {
            for table in OF_CONVERSATIONS {
                tx.execute(
                    &format!("DELETE FROM {table} WHERE instance_id = ?1 AND session_id = ?2"),
                    [&account, session],
                )?;
            }
            forget_links(&tx, &account, session)?;
        }
        tx.commit()?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "claude_records_tests.rs"]
mod tests;
