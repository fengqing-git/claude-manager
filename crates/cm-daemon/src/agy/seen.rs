//! What an account's agy showed last, kept for while its Linux is stopped, over the daemon's
//! restarts too.

use std::collections::HashMap;
use std::sync::Arc;

use cm_chat_proto::ModelChoice;
use cm_model::InstanceId;
use cm_proto::{ProviderProblem, ProviderQuota, ProviderSignIn};
use cm_store::{ProviderAccountRecord, ProviderSeen};
use jiff::Timestamp;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use super::AGY;
use crate::store_handle::StoreHandle;

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Seen {
    pub(super) version: Option<String>,
    pub(super) sign_in: ProviderSignIn,
    pub(super) problem: Option<ProviderProblem>,
    pub(super) models: Option<Arc<KeptModels>>,
    pub(super) quota: Option<ProviderQuota>,
}

impl Default for Seen {
    fn default() -> Self {
        Self {
            version: None,
            sign_in: ProviderSignIn::Unread,
            problem: None,
            models: None,
            quota: None,
        }
    }
}

/// The models as agy last listed them.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct KeptModels {
    pub(super) models: Vec<ModelChoice>,
    pub(super) default_model: Option<String>,
    pub(super) read_at: Option<Timestamp>,
}

impl From<ProviderAccountRecord> for Seen {
    /// What a later version of the app knew of is not known here.
    fn from(record: ProviderAccountRecord) -> Self {
        let sign_in = parsed(record.sign_in).filter(|now| *now != ProviderSignIn::Unknown);
        Self {
            version: record.version,
            sign_in: sign_in.unwrap_or(ProviderSignIn::Unread),
            problem: parsed(record.problem).filter(|now| *now != ProviderProblem::Unknown),
            models: parsed(record.models).map(Arc::new),
            quota: parsed(record.quota),
        }
    }
}

impl Seen {
    /// What of this is not as it was `before`, each as the database keeps it.
    fn changes(&self, before: &Self) -> Vec<(ProviderSeen, Option<String>)> {
        let mut changes = Vec::new();
        if self.version != before.version {
            changes.push((ProviderSeen::Version, self.version.clone()));
        }
        if self.sign_in != before.sign_in {
            let is_read = self.sign_in != ProviderSignIn::Unread;
            let sign_in = is_read.then_some(&self.sign_in).and_then(written);
            changes.push((ProviderSeen::SignIn, sign_in));
        }
        if self.problem != before.problem {
            let problem = self.problem.as_ref().and_then(written);
            changes.push((ProviderSeen::Problem, problem));
        }
        if self.models != before.models {
            let models = self.models.as_deref().and_then(written);
            changes.push((ProviderSeen::Models, models));
        }
        if self.quota != before.quota {
            let quota = self.quota.as_ref().and_then(written);
            changes.push((ProviderSeen::Quota, quota));
        }
        changes
    }
}

fn parsed<T: DeserializeOwned>(text: Option<String>) -> Option<T> {
    serde_json::from_str(&text?).ok()
}

fn written(value: &impl Serialize) -> Option<String> {
    serde_json::to_string(value).ok()
}

/// Each account's, and how many of its conversations run at once where somebody chose.
pub(super) async fn load(store: &StoreHandle) -> HashMap<InstanceId, (Seen, Option<u32>)> {
    match store.call(|store| store.provider_accounts(AGY)).await {
        Ok(saved) => saved
            .into_iter()
            .map(|record| (record.instance, (record.chat_limit, record)))
            .map(|(id, (limit, record))| (id, (record.into(), limit)))
            .collect(),
        Err(error) => {
            tracing::warn!(code = %error.code, "what the accounts' agy showed last could not be read");
            HashMap::new()
        }
    }
}

/// Keeps what of `now` is not as it was `before`, which is what the database has.
pub(super) async fn save(store: &StoreHandle, id: InstanceId, before: &Seen, now: &Seen) {
    for (what, value) in now.changes(before) {
        let saved = store
            .call(move |store| store.save_provider_seen(id, AGY, what, value.as_deref()))
            .await;
        if let Err(error) = saved {
            tracing::warn!(instance = %id, ?what, code = %error.code, "what an account's agy shows could not be kept");
        }
    }
}

#[cfg(test)]
mod tests {
    use cm_proto::{ProviderQuotaGroup, ProviderQuotaWindow, QuotaWindowKind};

    use super::*;

    fn seen() -> Seen {
        Seen {
            version: Some("1.6.6".into()),
            sign_in: ProviderSignIn::Account {
                email: Some("zoe@example.com".into()),
                plan: None,
            },
            problem: Some(ProviderProblem::Suspended {
                words: "This account was switched off.\nWrite to us.".into(),
                appeal_page: Some("https://support.example.com/appeal".into()),
                at: Timestamp::UNIX_EPOCH,
            }),
            models: Some(Arc::new(KeptModels {
                models: vec![ModelChoice {
                    id: "gemini-4-neon".into(),
                    label: "Gemini 4 Neon".into(),
                    efforts: Some(vec!["low".into(), "high".into()]),
                    ..ModelChoice::default()
                }],
                default_model: Some("gemini-4-neon".into()),
                read_at: Some(Timestamp::UNIX_EPOCH),
            })),
            quota: Some(ProviderQuota {
                provider: AGY,
                groups: vec![ProviderQuotaGroup {
                    id: "gemini".into(),
                    name: Some("Gemini".into()),
                    windows: vec![ProviderQuotaWindow {
                        kind: QuotaWindowKind::Weekly,
                        percent: 44,
                        resets_at: None,
                        minutes: Some(10_080),
                    }],
                    is_reached: false,
                }],
                plan: None,
                read_at: Some(Timestamp::UNIX_EPOCH),
            }),
        }
    }

    fn record() -> ProviderAccountRecord {
        ProviderAccountRecord {
            instance: InstanceId::generate(),
            provider: AGY,
            version: None,
            sign_in: None,
            problem: None,
            models: None,
            quota: None,
            chat_limit: None,
        }
    }

    /// `seen` after the database had it.
    fn kept(seen: &Seen) -> Seen {
        let mut record = record();
        for (what, value) in seen.changes(&Seen::default()) {
            match what {
                ProviderSeen::Version => record.version = value,
                ProviderSeen::SignIn => record.sign_in = value,
                ProviderSeen::Problem => record.problem = value,
                ProviderSeen::Models => record.models = value,
                ProviderSeen::Quota => record.quota = value,
            }
        }
        record.into()
    }

    #[test]
    fn it_comes_back_as_it_was_a_suspension_too() {
        assert_eq!(kept(&seen()), seen());
        assert_eq!(kept(&Seen::default()), Seen::default());
    }

    #[test]
    fn only_what_changed_is_written() {
        let before = seen();
        assert!(before.changes(&before).is_empty());
        let now = Seen {
            sign_in: ProviderSignIn::SignedOut,
            problem: None,
            quota: None,
            ..before.clone()
        };
        let signed_out = Some(r#"{"kind":"signedOut"}"#.to_owned());
        let expected = vec![
            (ProviderSeen::SignIn, signed_out),
            (ProviderSeen::Problem, None),
            (ProviderSeen::Quota, None),
        ];
        assert_eq!(now.changes(&before), expected);
        let forgotten = Seen {
            sign_in: ProviderSignIn::Unread,
            ..before.clone()
        };
        assert_eq!(forgotten.changes(&before), [(ProviderSeen::SignIn, None)]);
    }

    #[test]
    fn what_cannot_be_read_was_not_seen() {
        let record = ProviderAccountRecord {
            version: Some("1.6.6".into()),
            sign_in: Some(r#"{"kind":"borrowed"}"#.into()),
            problem: Some(r#"{"kind":"tired"}"#.into()),
            models: Some("[".into()),
            quota: Some("{}".into()),
            ..record()
        };
        let expected = Seen {
            version: Some("1.6.6".into()),
            ..Seen::default()
        };
        assert_eq!(Seen::from(record), expected);
    }
}
