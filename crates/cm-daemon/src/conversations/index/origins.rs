//! Which account started each library conversation an account did, from the accounts' origin
//! logs (`docs/conversation-sync.md` 〈來源〉), read again only when a log changed. Blocking.

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::time::SystemTime;

use cm_model::InstanceId;

use super::super::read_origins;

#[derive(Debug, Default)]
pub(super) struct OriginMemo {
    logs: HashMap<InstanceId, Log>,
}

#[derive(Debug)]
struct Log {
    key: Option<(u64, Option<SystemTime>)>,
    sessions: Vec<String>,
}

impl OriginMemo {
    /// Every session an account's log records, with that account; `accounts` in the order the
    /// accounts are kept, the first to record a session winning. Accounts not listed are
    /// forgotten.
    pub(super) fn started(
        &mut self,
        accounts: &[(InstanceId, PathBuf)],
    ) -> HashMap<String, InstanceId> {
        self.logs
            .retain(|id, _| accounts.iter().any(|(account, _)| account == id));
        let mut started = HashMap::new();
        for (id, path) in accounts {
            let key = fs::metadata(path)
                .ok()
                .map(|metadata| (metadata.len(), metadata.modified().ok()));
            let log = self.logs.entry(*id).or_insert_with(|| Log {
                key: None,
                sessions: Vec::new(),
            });
            if log.key != key || key.is_none() {
                log.sessions = read_origins(path)
                    .into_iter()
                    .map(|origin| origin.session.to_ascii_lowercase())
                    .collect();
                log.key = key;
            }
            for session in &log.sessions {
                started.entry(session.clone()).or_insert(*id);
            }
        }
        started
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SESSION: &str = "0b4d5f6e-1111-4222-8333-944455556666";
    const OTHER: &str = "1c5e6f7a-2222-4333-8444-a55566667777";

    fn line(session: &str) -> String {
        cm_conversations::Origin {
            session: session.into(),
            project: "-Users-me-app".into(),
            account: "x".into(),
            at: 1,
        }
        .line()
    }

    #[test]
    fn the_first_account_to_record_a_session_started_it() {
        let directory = tempfile::tempdir().unwrap();
        let (one, two) = (InstanceId::generate(), InstanceId::generate());
        let first = directory.path().join("one.jsonl");
        let second = directory.path().join("two.jsonl");
        fs::write(&first, line(SESSION)).unwrap();
        fs::write(&second, format!("{}{}", line(SESSION), line(OTHER))).unwrap();
        let mut memo = OriginMemo::default();
        let accounts = [(one, first.clone()), (two, second)];
        let started = memo.started(&accounts);
        assert_eq!(started.get(SESSION), Some(&one));
        assert_eq!(started.get(OTHER), Some(&two));

        // A log that changed is read again; a gone account is forgotten.
        fs::write(&first, format!("{}{}", line(SESSION), line(OTHER))).unwrap();
        let started = memo.started(&accounts[..1]);
        assert_eq!(started.get(OTHER), Some(&one));
        assert_eq!(memo.logs.len(), 1);
        assert!(memo.started(&[]).is_empty());
    }
}
