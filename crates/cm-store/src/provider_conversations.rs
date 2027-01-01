//! Whose each conversation is, for every provider after Codex, written down before its first
//! message. The account's lists are made from these, so they are there while its Linux is off too.

use cm_model::{InstanceId, Provider};
use jiff::Timestamp;
use rusqlite::{OptionalExtension, Row, params};

use crate::Store;
use crate::convert::{millis, parsed, timestamp};
use crate::error::StoreError;
use crate::instances::has_column;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderConversation {
    pub conversation: String,
    pub provider: Provider,
    pub cwd: String,
    /// The name it was given.
    pub title: Option<String>,
    /// How what was first said in it begins; empty: it began with nothing but a paste.
    pub preview: Option<String>,
    /// It ran without anybody, and nobody took it up here.
    pub is_headless: bool,
    pub created_at: Timestamp,
    /// When it was last spoken in.
    pub updated_at: Timestamp,
}

const COLUMNS: &str =
    "conversation_id, provider, cwd, title, preview, is_headless, created_at, updated_at";

fn from_row(row: &Row<'_>) -> rusqlite::Result<ProviderConversation> {
    Ok(ProviderConversation {
        conversation: row.get("conversation_id")?,
        provider: parsed(row, "provider", str::parse::<Provider>)?,
        cwd: row.get("cwd")?,
        title: row.get("title")?,
        preview: row.get("preview")?,
        is_headless: row.get("is_headless")?,
        created_at: timestamp(row, "created_at")?,
        updated_at: timestamp(row, "updated_at")?,
    })
}

impl Store {
    /// Whose it is by what was written down: Codex's list first, then these; `None` for one nobody
    /// wrote down.
    pub fn provider_of_conversation(
        &self,
        instance: InstanceId,
        conversation: &str,
    ) -> Result<Option<Provider>, StoreError> {
        if self.is_codex_thread(instance, conversation)? {
            return Ok(Some(Provider::Codex));
        }
        let provider = self
            .conn
            .prepare_cached(
                "SELECT provider FROM provider_conversations \
                 WHERE instance_id = ?1 AND conversation_id = ?2",
            )?
            .query_row(params![instance.to_string(), conversation], |row| {
                parsed(row, "provider", str::parse::<Provider>)
            })
            .optional()?;
        Ok(provider)
    }

    /// The account's with `provider`, last spoken in first, without those the person deleted.
    pub fn provider_conversations(
        &self,
        instance: InstanceId,
        provider: Provider,
    ) -> Result<Vec<ProviderConversation>, StoreError> {
        let mut statement = self.conn.prepare_cached(&format!(
            "SELECT {COLUMNS} FROM provider_conversations \
             WHERE instance_id = ?1 AND provider = ?2 AND wants_delete = 0 \
             ORDER BY updated_at DESC, conversation_id"
        ))?;
        let conversations = statement
            .query_map([&*instance.to_string(), provider.as_str()], from_row)?
            .collect::<Result<_, _>>()?;
        Ok(conversations)
    }

    /// Adds one, or writes what is new of it: whose it is and when it was made stay, a name or a
    /// preview left out leaves the one it has, and one that somebody took up is headless no more.
    /// Nothing for an account that is gone, or has no such agent.
    pub fn note_provider_conversation(
        &mut self,
        instance: InstanceId,
        conversation: &ProviderConversation,
    ) -> Result<(), StoreError> {
        let has = has_column(conversation.provider);
        self.conn
            .prepare_cached(&format!(
                "INSERT INTO provider_conversations (instance_id, {COLUMNS}) \
                 SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9 \
                 WHERE EXISTS (SELECT 1 FROM instances WHERE id = ?1 AND {has} = 1) \
                 ON CONFLICT (instance_id, conversation_id) DO UPDATE SET cwd = excluded.cwd, \
                 title = COALESCE(excluded.title, title), \
                 preview = COALESCE(excluded.preview, preview), \
                 is_headless = min(is_headless, excluded.is_headless), \
                 updated_at = max(updated_at, excluded.updated_at) \
                 WHERE provider = excluded.provider"
            ))?
            .execute(params![
                instance.to_string(),
                conversation.conversation,
                conversation.provider.as_str(),
                conversation.cwd,
                conversation.title,
                conversation.preview,
                conversation.is_headless,
                millis(conversation.created_at),
                millis(conversation.updated_at),
            ])?;
        Ok(())
    }

    /// The person deleted them, and their provider still has them: they are in no list, and to be
    /// deleted there.
    pub fn mark_provider_conversations_deleted(
        &mut self,
        instance: InstanceId,
        conversations: &[String],
    ) -> Result<(), StoreError> {
        self.each_provider_conversation(
            "UPDATE provider_conversations SET wants_delete = 1 \
             WHERE instance_id = ?1 AND conversation_id = ?2",
            instance,
            conversations,
        )
    }

    /// It is not to be deleted any more.
    pub fn keep_provider_conversation(
        &mut self,
        instance: InstanceId,
        conversation: &str,
    ) -> Result<(), StoreError> {
        self.conn.execute(
            "UPDATE provider_conversations SET wants_delete = 0 \
             WHERE instance_id = ?1 AND conversation_id = ?2",
            params![instance.to_string(), conversation],
        )?;
        Ok(())
    }

    /// Those that the person deleted and their provider still has.
    pub fn provider_conversations_to_delete(
        &self,
        instance: InstanceId,
        provider: Provider,
    ) -> Result<Vec<String>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT conversation_id FROM provider_conversations \
             WHERE instance_id = ?1 AND provider = ?2 AND wants_delete = 1 \
             ORDER BY updated_at DESC, conversation_id",
        )?;
        let conversations = statement
            .query_map([&*instance.to_string(), provider.as_str()], |row| {
                row.get(0)
            })?
            .collect::<Result<_, _>>()?;
        Ok(conversations)
    }

    /// Forgets those that their provider has no more.
    pub fn forget_provider_conversations(
        &mut self,
        instance: InstanceId,
        conversations: &[String],
    ) -> Result<(), StoreError> {
        self.each_provider_conversation(
            "DELETE FROM provider_conversations WHERE instance_id = ?1 AND conversation_id = ?2",
            instance,
            conversations,
        )
    }

    /// Forgets all of the account's with `provider`, whose records went with it.
    pub fn forget_provider(
        &mut self,
        instance: InstanceId,
        provider: Provider,
    ) -> Result<(), StoreError> {
        self.conn.execute(
            "DELETE FROM provider_conversations WHERE instance_id = ?1 AND provider = ?2",
            [&*instance.to_string(), provider.as_str()],
        )?;
        Ok(())
    }

    fn each_provider_conversation(
        &mut self,
        sql: &str,
        instance: InstanceId,
        conversations: &[String],
    ) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        for conversation in conversations {
            tx.execute(sql, [&instance.to_string(), conversation])?;
        }
        tx.commit()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;
    use crate::engines::tests::account;

    const AGY: Provider = Provider::Antigravity;

    fn at(second: i64) -> Timestamp {
        Timestamp::from_second(second).unwrap()
    }

    fn conversation(id: &str, spoken: i64) -> ProviderConversation {
        ProviderConversation {
            conversation: id.to_owned(),
            provider: AGY,
            cwd: "/Users/me/app".to_owned(),
            title: None,
            preview: Some("Fix it".to_owned()),
            is_headless: false,
            created_at: at(1),
            updated_at: at(spoken),
        }
    }

    fn with_antigravity() -> (Store, InstanceId) {
        let mut store = Store::open_in_memory().unwrap();
        let instance = account(&mut store).id;
        store.set_has_antigravity(instance, true, at(0)).unwrap();
        (store, instance)
    }

    fn listed(store: &Store, instance: InstanceId) -> Vec<String> {
        let listed = store.provider_conversations(instance, AGY).unwrap();
        listed.into_iter().map(|one| one.conversation).collect()
    }

    #[test]
    fn a_conversation_keeps_its_provider_and_when_it_was_made() {
        let (mut store, instance) = with_antigravity();
        assert_eq!(
            store.provider_of_conversation(instance, "s-1").unwrap(),
            None
        );
        let mut first = conversation("s-1", 2);
        first.is_headless = true;
        store.note_provider_conversation(instance, &first).unwrap();
        store
            .note_provider_conversation(instance, &conversation("s-2", 3))
            .unwrap();
        assert_eq!(listed(&store, instance), ["s-2", "s-1"]);

        let later = ProviderConversation {
            title: Some("The fix".to_owned()),
            preview: None,
            created_at: at(8),
            ..conversation("s-1", 9)
        };
        store.note_provider_conversation(instance, &later).unwrap();
        // One heard late, and with less in it.
        store
            .note_provider_conversation(instance, &conversation("s-1", 4))
            .unwrap();
        let known = store.provider_conversations(instance, AGY).unwrap();
        assert_eq!(
            known,
            [
                ProviderConversation {
                    title: Some("The fix".to_owned()),
                    ..conversation("s-1", 9)
                },
                conversation("s-2", 3),
            ]
        );

        store.set_has_codex(instance, true, at(0)).unwrap();
        let anothers = ProviderConversation {
            provider: Provider::Codex,
            cwd: "/elsewhere".to_owned(),
            ..conversation("s-1", 20)
        };
        store
            .note_provider_conversation(instance, &anothers)
            .unwrap();
        assert_eq!(store.provider_conversations(instance, AGY).unwrap(), known);
        let whose = |id: &str| store.provider_of_conversation(instance, id).unwrap();
        assert_eq!(whose("s-1"), Some(AGY));
        let other = InstanceId::generate();
        assert_eq!(store.provider_of_conversation(other, "s-1").unwrap(), None);
    }

    #[test]
    fn codexs_own_list_says_first_whose_one_is() {
        let (mut store, instance) = with_antigravity();
        let id = "0f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
        store
            .note_provider_conversation(instance, &conversation(id, 2))
            .unwrap();
        let whose = |store: &Store| store.provider_of_conversation(instance, id).unwrap();
        assert_eq!(whose(&store), Some(AGY));
        store
            .conn
            .execute(
                "INSERT INTO codex_threads (instance_id, thread_id, cwd, created_at, updated_at) \
                 VALUES (?1, ?2, '/Users/me/app', 0, 0)",
                params![instance.to_string(), id],
            )
            .unwrap();
        assert_eq!(whose(&store), Some(Provider::Codex));
    }

    #[test]
    fn one_the_person_deleted_is_in_no_list_and_still_the_providers() {
        let (mut store, instance) = with_antigravity();
        for id in ["s-1", "s-2", "s-3"] {
            store
                .note_provider_conversation(instance, &conversation(id, 2))
                .unwrap();
        }
        let deleted = ["s-1".to_owned(), "s-3".to_owned()];
        store
            .mark_provider_conversations_deleted(instance, &deleted)
            .unwrap();
        // The program still lists it.
        store
            .note_provider_conversation(instance, &conversation("s-1", 9))
            .unwrap();
        let to_delete = |store: &Store| {
            store
                .provider_conversations_to_delete(instance, AGY)
                .unwrap()
        };
        assert_eq!(listed(&store, instance), ["s-2"]);
        assert_eq!(to_delete(&store), deleted);
        let whose = store.provider_of_conversation(instance, "s-1").unwrap();
        assert_eq!(whose, Some(AGY));

        store
            .forget_provider_conversations(instance, &deleted[..1])
            .unwrap();
        assert_eq!(to_delete(&store), ["s-3"]);
        let whose = store.provider_of_conversation(instance, "s-1").unwrap();
        assert_eq!(whose, None);

        store.keep_provider_conversation(instance, "s-3").unwrap();
        assert!(to_delete(&store).is_empty());
        assert_eq!(listed(&store, instance).len(), 2, "it is in the list again");
    }

    #[test]
    fn they_stay_for_when_the_provider_comes_back() {
        let (mut store, instance) = with_antigravity();
        let note = |store: &mut Store, id: &str| {
            store
                .note_provider_conversation(instance, &conversation(id, 2))
                .unwrap();
        };
        note(&mut store, "s-1");
        store.set_has_antigravity(instance, false, at(3)).unwrap();
        note(&mut store, "s-2");
        store.set_has_antigravity(instance, true, at(4)).unwrap();
        assert_eq!(listed(&store, instance), ["s-1"]);

        store.forget_provider(instance, Provider::Codex).unwrap();
        assert_eq!(listed(&store, instance), ["s-1"]);
        store.forget_provider(instance, AGY).unwrap();
        assert!(listed(&store, instance).is_empty());

        note(&mut store, "s-1");
        store.delete_instance(instance, false).unwrap();
        assert!(listed(&store, instance).is_empty());
        note(&mut store, "s-1");
        assert!(listed(&store, instance).is_empty(), "the account is gone");
    }
}
