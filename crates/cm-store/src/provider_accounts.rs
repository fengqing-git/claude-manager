//! What `codex.rs` is to Codex, for every provider after it: what each account's agent showed
//! last, for when its Linux is off. All but the version is the JSON the daemon saved. Never a key
//! or a token.

use cm_model::{Instance, InstanceId, Provider};
use jiff::Timestamp;
use rusqlite::{Connection, params};

use crate::convert::{millis, parsed};
use crate::error::StoreError;
use crate::instances::{has_column, not_found};
use crate::{StagedRestore, Store};

/// One account's agent, as saved; `None` for what was never read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderAccountRecord {
    pub instance: InstanceId,
    pub provider: Provider,
    pub version: Option<String>,
    pub sign_in: Option<String>,
    pub problem: Option<String>,
    pub models: Option<String>,
    pub quota: Option<String>,
    /// How many of its programs run at once; `None` is as many as is usual.
    pub chat_limit: Option<u32>,
}

/// One thing of an account's agent, saved on its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderSeen {
    Version,
    SignIn,
    Problem,
    Models,
    Quota,
}

impl ProviderSeen {
    const fn column(self) -> &'static str {
        match self {
            Self::Version => "version",
            Self::SignIn => "sign_in",
            Self::Problem => "problem",
            Self::Models => "models",
            Self::Quota => "quota",
        }
    }
}

impl Store {
    /// Records whether the account has Antigravity, and answers the account as it is then. What
    /// was seen of one that goes is forgotten with it, all but that it was there
    /// ([`Store::ever_had_antigravity`]); whose its conversations are is not
    /// ([`Store::forget_provider`]).
    pub fn set_has_antigravity(
        &mut self,
        instance: InstanceId,
        has_antigravity: bool,
        now: Timestamp,
    ) -> Result<Instance, StoreError> {
        let id = instance.to_string();
        let tx = self.conn.transaction()?;
        let changed = tx.execute(
            "UPDATE instances SET has_antigravity = ?2, updated_at = ?3 WHERE id = ?1",
            params![id, has_antigravity, millis(now)],
        )?;
        if changed == 0 {
            return Err(not_found(instance));
        }
        if !has_antigravity {
            tx.execute(
                "REPLACE INTO provider_accounts (instance_id, provider) VALUES (?1, ?2)",
                [id.as_str(), Provider::Antigravity.as_str()],
            )?;
        }
        tx.commit()?;
        self.instance(instance)?.ok_or_else(|| not_found(instance))
    }

    /// Whether the account has Antigravity, or had it once.
    pub fn ever_had_antigravity(&self, instance: InstanceId) -> Result<bool, StoreError> {
        let has = "SELECT EXISTS (SELECT 1 FROM instances WHERE id = ?1 AND has_antigravity = 1) \
             OR EXISTS (SELECT 1 FROM provider_accounts WHERE instance_id = ?1 AND provider = ?2)";
        let given = [&*instance.to_string(), Provider::Antigravity.as_str()];
        Ok(self.conn.query_row(has, given, |row| row.get(0))?)
    }

    /// Also of accounts that have none any more, of which nothing is known.
    pub fn provider_accounts(
        &self,
        provider: Provider,
    ) -> Result<Vec<ProviderAccountRecord>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT instance_id, version, sign_in, problem, models, quota, chat_limit \
             FROM provider_accounts WHERE provider = ?1 ORDER BY instance_id",
        )?;
        let found = statement
            .query_map([provider.as_str()], |row| {
                Ok(ProviderAccountRecord {
                    instance: parsed(row, "instance_id", str::parse::<InstanceId>)?,
                    provider,
                    version: row.get("version")?,
                    sign_in: row.get("sign_in")?,
                    problem: row.get("problem")?,
                    models: row.get("models")?,
                    quota: row.get("quota")?,
                    chat_limit: row.get("chat_limit")?,
                })
            })?
            .collect::<Result<_, _>>()?;
        Ok(found)
    }

    /// Saves one thing and leaves the others as they are; `None` is not read, and of a problem that
    /// there is none. Nothing for an account that is gone, or has no such agent any more.
    pub fn save_provider_seen(
        &mut self,
        instance: InstanceId,
        provider: Provider,
        what: ProviderSeen,
        value: Option<&str>,
    ) -> Result<(), StoreError> {
        save(&self.conn, instance, provider, what.column(), value)
    }

    /// How many of its programs run at once; `None` is as many as is usual.
    pub fn set_provider_chat_limit(
        &mut self,
        instance: InstanceId,
        provider: Provider,
        limit: Option<u32>,
    ) -> Result<(), StoreError> {
        save(&self.conn, instance, provider, "chat_limit", limit)
    }
}

impl StagedRestore<'_> {
    /// As [`Store::save_provider_seen`], with the restore.
    pub fn save_provider_seen(
        &mut self,
        instance: InstanceId,
        provider: Provider,
        what: ProviderSeen,
        value: Option<&str>,
    ) -> Result<(), StoreError> {
        save(&self.tx, instance, provider, what.column(), value)
    }
}

fn save(
    conn: &Connection,
    instance: InstanceId,
    provider: Provider,
    column: &str,
    value: impl rusqlite::ToSql,
) -> Result<(), StoreError> {
    let has = has_column(provider);
    conn.execute(
        &format!(
            "INSERT INTO provider_accounts (instance_id, provider, {column}) \
             SELECT ?1, ?2, ?3 WHERE EXISTS (SELECT 1 FROM instances WHERE id = ?1 AND {has} = 1) \
             ON CONFLICT (instance_id, provider) DO UPDATE SET {column} = excluded.{column}"
        ),
        params![instance.to_string(), provider.as_str(), value],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;
    use crate::engines::tests::{account, named};

    const AGY: Provider = Provider::Antigravity;

    fn with_antigravity(store: &mut Store) -> InstanceId {
        let instance = account(store).id;
        let now = Timestamp::UNIX_EPOCH;
        store.set_has_antigravity(instance, true, now).unwrap().id
    }

    fn nothing(instance: InstanceId) -> ProviderAccountRecord {
        ProviderAccountRecord {
            instance,
            provider: AGY,
            version: None,
            sign_in: None,
            problem: None,
            models: None,
            quota: None,
            chat_limit: None,
        }
    }

    #[test]
    fn each_thing_is_saved_on_its_own() {
        let mut store = Store::open_in_memory().unwrap();
        let instance = with_antigravity(&mut store);
        assert!(store.provider_accounts(AGY).unwrap().is_empty());
        let mut expected = nothing(instance);
        store
            .set_provider_chat_limit(instance, AGY, Some(3))
            .unwrap();
        expected.chat_limit = Some(3);
        for (what, value) in [
            (ProviderSeen::Version, "1.6.6"),
            (ProviderSeen::SignIn, r#"{"kind":"apiKey"}"#),
            (ProviderSeen::Problem, r#"{"kind":"suspended"}"#),
            (ProviderSeen::Models, "[]"),
            (ProviderSeen::Quota, r#"{"groups":[]}"#),
        ] {
            store
                .save_provider_seen(instance, AGY, what, Some(value))
                .unwrap();
            let field = match what {
                ProviderSeen::Version => &mut expected.version,
                ProviderSeen::SignIn => &mut expected.sign_in,
                ProviderSeen::Problem => &mut expected.problem,
                ProviderSeen::Models => &mut expected.models,
                ProviderSeen::Quota => &mut expected.quota,
            };
            *field = Some(value.to_owned());
            assert_eq!(store.provider_accounts(AGY).unwrap(), [expected.clone()]);
        }
        store
            .save_provider_seen(instance, AGY, ProviderSeen::Problem, None)
            .unwrap();
        store.set_provider_chat_limit(instance, AGY, None).unwrap();
        (expected.problem, expected.chat_limit) = (None, None);
        assert_eq!(store.provider_accounts(AGY).unwrap(), [expected]);
        assert!(store.provider_accounts(Provider::Codex).unwrap().is_empty());
    }

    #[test]
    fn too_much_is_refused_and_everything_goes_with_the_account() {
        let mut store = Store::open_in_memory().unwrap();
        let instance = with_antigravity(&mut store);
        for (what, most) in [
            (ProviderSeen::SignIn, 4096),
            (ProviderSeen::Problem, 16_384),
            (ProviderSeen::Quota, 16_384),
            (ProviderSeen::Models, 262_144),
        ] {
            let mut save = |value: &str| {
                store
                    .save_provider_seen(instance, AGY, what, Some(value))
                    .is_ok()
            };
            assert!(save(&"x".repeat(most)), "{what:?}");
            assert!(!save(&"x".repeat(most + 1)), "{what:?}");
            // Bytes, not characters.
            assert!(!save(&"\u{4e2d}".repeat(most / 2)), "{what:?}");
        }
        for (limit, is_taken) in [(0, false), (1, true), (1024, true), (1025, false)] {
            let saved = store.set_provider_chat_limit(instance, AGY, Some(limit));
            assert_eq!(saved.is_ok(), is_taken, "{limit}");
        }

        store.delete_instance(instance, false).unwrap();
        let version = Some("1.6.6");
        store
            .save_provider_seen(instance, AGY, ProviderSeen::Version, version)
            .unwrap();
        assert!(
            store.provider_accounts(AGY).unwrap().is_empty(),
            "nothing for an account that is gone"
        );
    }

    #[test]
    fn one_that_goes_takes_what_was_seen_of_it() {
        let mut store = Store::open_in_memory().unwrap();
        let never = named(&mut store, "other");
        let instance = with_antigravity(&mut store);
        let version = Some("1.6.6");
        let see = |store: &mut Store| {
            store
                .save_provider_seen(instance, AGY, ProviderSeen::Version, version)
                .unwrap();
        };
        assert!(!store.ever_had_antigravity(never.id).unwrap());
        assert!(store.ever_had_antigravity(instance).unwrap());
        see(&mut store);
        let now = Timestamp::from_second(9).unwrap();
        let left = store.set_has_antigravity(instance, false, now).unwrap();
        assert!(left.has_claude && !left.has_antigravity);
        assert_eq!(left.updated_at, now);
        // Whoever still held something of it to save comes too late.
        see(&mut store);
        store
            .set_provider_chat_limit(instance, AGY, Some(3))
            .unwrap();
        for _ in 0..2 {
            assert_eq!(store.provider_accounts(AGY).unwrap(), [nothing(instance)]);
            assert!(store.ever_had_antigravity(instance).unwrap());
            store.set_has_antigravity(instance, true, now).unwrap();
        }
        assert!(!store.ever_had_antigravity(never.id).unwrap());
        store.set_has_antigravity(instance, false, now).unwrap();
        store.delete_instance(instance, false).unwrap();
        assert!(!store.ever_had_antigravity(instance).unwrap());
        let unknown = store.set_has_antigravity(InstanceId::generate(), true, now);
        assert!(matches!(unknown, Err(StoreError::NotFound { .. })));
    }

    #[test]
    fn an_account_keeps_one_of_the_three() {
        let mut store = Store::open_in_memory().unwrap();
        let instance = with_antigravity(&mut store);
        let now = Timestamp::UNIX_EPOCH;
        store.set_has_claude(instance, false, now).unwrap();
        store.set_has_antigravity(instance, false, now).unwrap_err();
        assert!(store.instance(instance).unwrap().unwrap().has_antigravity);
        store.set_has_codex(instance, true, now).unwrap();
        let left = store.set_has_antigravity(instance, false, now).unwrap();
        assert!(left.providers().eq([Provider::Codex]));
    }
}
