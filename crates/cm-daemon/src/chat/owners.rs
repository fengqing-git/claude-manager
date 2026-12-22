//! Which account a conversation belongs to when more than one sees it (docs/daemon-chat/remote.md,
//! 接上聊天服務). A library folder shared with several accounts holds one record of each of its
//! conversations, and every one of those accounts lists it; a phone takes a session id for one
//! conversation of a computer. So such a folder is read once, for the first of its accounts, and
//! each conversation in it goes to one account: the one that runs it now, else the one whose
//! host here ran it last, else the one whose origin log says it started it, else the first whose
//! Linux runs, else the first (accounts in the order they were made).
//!
//! A phone that takes such a conversation up again prefers, among those, the accounts whose Linux
//! runs as the Claude sign-in its record names (`session_owner`): Claude Code asks no one there
//! whose it is.
//!
//! What runs a conversation the service does not: a tab on the app's own engine (the daemon
//! knows its session once the plugin says `hello`), Claude Manager's background review of it,
//! and, while such a tab has not said, any Claude Code its account's Linux has open.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use cm_conversations::history::ListSource;
use cm_proto::chat::{ChatRef, InstanceId};
use futures::StreamExt;
use futures::stream::FuturesUnordered;

use super::service::ChatService;

/// The accounts that see a conversation in a shared folder, oldest first, and what tells them
/// apart.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Sharing {
    pub(crate) accounts: Vec<InstanceId>,
    /// The account whose origin log says it started the conversation.
    pub(crate) started_by: Option<InstanceId>,
    /// Those of `accounts` whose Linux runs.
    pub(crate) up: Vec<InstanceId>,
}

/// What the service itself knows of a conversation.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Known {
    /// The account that runs it now: a runner of the service's, or a tab on the app's engine.
    pub(crate) running: Option<InstanceId>,
    /// The account of the newest host here that ran it.
    pub(crate) last_ran: Option<InstanceId>,
}

impl Sharing {
    /// The account the conversation is listed and found under.
    pub(crate) fn owner(&self, known: Known) -> Option<InstanceId> {
        let among =
            |account: Option<InstanceId>| account.filter(|account| self.accounts.contains(account));
        among(known.running)
            .or_else(|| among(known.last_ran))
            .or_else(|| among(self.started_by))
            .or_else(|| {
                self.accounts
                    .iter()
                    .copied()
                    .find(|account| self.up.contains(account))
            })
            .or_else(|| self.accounts.first().copied())
    }

    /// The account that takes the conversation up again: the one that runs it, else the one
    /// [`owner`](Self::owner) picks among those `signed_in` as whom its record names, else the
    /// one it picks among all.
    pub(crate) fn taker(&self, known: Known, signed_in: &[InstanceId]) -> Option<InstanceId> {
        if let Some(running) = known
            .running
            .filter(|account| self.accounts.contains(account))
        {
            return Some(running);
        }
        let preferred = Sharing {
            accounts: self
                .accounts
                .iter()
                .copied()
                .filter(|account| signed_in.contains(account))
                .collect(),
            ..self.clone()
        };
        preferred.owner(known).or_else(|| self.owner(known))
    }
}

/// Leaves each folder that several of `sources` read to the first of them, oldest account first;
/// gives every such folder with the accounts that read it.
pub(crate) fn share_out(sources: &mut [ListSource]) -> HashMap<PathBuf, Vec<InstanceId>> {
    sources.sort_by_key(|source| source.instance);
    let mut readers: HashMap<PathBuf, Vec<InstanceId>> = HashMap::new();
    for source in sources.iter_mut() {
        let instance = source.instance;
        source.folders.retain(|folder| {
            let readers = readers.entry(folder.clone()).or_default();
            let is_first = readers.is_empty();
            if !readers.contains(&instance) {
                readers.push(instance);
            }
            is_first
        });
    }
    readers.retain(|_, readers| readers.len() > 1);
    readers
}

/// The accounts that see each of `sessions` in one of the `shared` folders; those in none are
/// left out. Blocking.
pub(crate) fn sharers<'a>(
    shared: &HashMap<PathBuf, Vec<InstanceId>>,
    sessions: impl IntoIterator<Item = &'a str>,
) -> HashMap<String, Vec<InstanceId>> {
    let mut found: HashMap<String, Vec<InstanceId>> = HashMap::new();
    if shared.is_empty() {
        return found;
    }
    for session in sessions {
        for (folder, readers) in shared {
            if !has_record(folder, session) {
                continue;
            }
            let accounts = found.entry(session.to_owned()).or_default();
            for reader in readers {
                if !accounts.contains(reader) {
                    accounts.push(*reader);
                }
            }
        }
    }
    for accounts in found.values_mut() {
        accounts.sort_unstable();
    }
    found
}

pub(crate) fn has_record(folder: &Path, session: &str) -> bool {
    std::fs::symlink_metadata(folder.join(format!("{session}.jsonl")))
        .is_ok_and(|meta| meta.is_file())
}

/// Where a conversation the service does not run may be in use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct HeldElsewhere {
    /// The account it is open in, when that is known.
    pub(crate) account: Option<InstanceId>,
}

/// A Claude Desktop that keeps a conversation from being taken up here unasked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct InDesktop {
    pub(super) account: cm_model::InstanceId,
    /// Its Linux could not say in time whether it has the conversation open.
    pub(super) is_unsure: bool,
}

/// Which Claude Code of an account's Linux is asked about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Whose {
    Anyones,
    /// The one Claude Desktop runs.
    ClaudeDesktops,
}

/// What an account's Linux said of a conversation, when it is not that it is closed there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Said {
    Open(cm_model::InstanceId),
    /// It could not say in time.
    Nothing(cm_model::InstanceId),
}

fn chat_id(instance: cm_model::InstanceId) -> InstanceId {
    InstanceId::from(instance.as_uuid())
}

impl ChatService {
    /// The account that runs `session` now: a runner of the service's whose conversation goes
    /// on, else a tab on the app's engine.
    pub(crate) fn running_account(&self, session: &str) -> Option<InstanceId> {
        self.lives()
            .iter()
            .find_map(|live| {
                let status = live.runner.status().borrow().clone();
                let runs = status.chat.session == session
                    && status.ended.is_none()
                    && !live.is_stand_in(&status.chat);
                runs.then_some(status.chat.instance)
            })
            .or_else(|| self.surroundings.hosts.app_runs(session).map(chat_id))
    }

    pub(crate) async fn known(&self, session: &str) -> Known {
        Known {
            running: self.running_account(session),
            last_ran: self.surroundings.hosts.last_ran(session).await.map(chat_id),
        }
    }

    /// Whether `chat`, read from its record, is in use all the same: under another account's
    /// runner or tab on the app's engine, on its way to an account's Claude Desktop, or in a
    /// Claude Code of an account that sees it and whose Claude Desktop runs, or whose tab on the
    /// app's engine has not said yet which session it runs (both asked of that account's Linux).
    /// One that cannot be told counts as in use.
    pub(crate) async fn held_elsewhere(&self, chat: &ChatRef) -> Option<HeldElsewhere> {
        let session = &chat.session;
        let going = || self.desktops_taking_up(session).first().copied();
        let running = self.running_account(session);
        if let Some(account) = running.or_else(|| going().map(chat_id)) {
            return Some(HeldElsewhere {
                account: Some(account),
            });
        }
        let mut asked = self.surroundings.hosts.unnamed_app_tabs();
        asked.extend(self.surroundings.archive.with_claude_desktop());
        asked.sort_unstable();
        asked.dedup();
        let said = self.ask_where_open(chat, asked, Whose::Anyones).await?;
        Some(HeldElsewhere {
            account: match said {
                Said::Open(account) => Some(chat_id(account)),
                Said::Nothing(_) => None,
            },
        })
    }

    /// The Claude Desktop that has `chat` open, of the accounts that see it, or that may have it
    /// open: the person decides then too.
    pub(super) async fn open_in_desktop(&self, chat: &ChatRef) -> Option<InDesktop> {
        let asked = self.surroundings.archive.with_claude_desktop();
        let said = self
            .ask_where_open(chat, asked, Whose::ClaudeDesktops)
            .await?;
        let (Said::Open(account) | Said::Nothing(account)) = said;
        Some(InDesktop {
            account,
            is_unsure: matches!(said, Said::Nothing(_)),
        })
    }

    /// Asks the Linux of those of `accounts` that see `chat`, all at once, so that a slow one
    /// keeps nobody else's conversation waiting: one that has it open, else one that could not
    /// say.
    async fn ask_where_open(
        &self,
        chat: &ChatRef,
        accounts: Vec<cm_model::InstanceId>,
        whose: Whose,
    ) -> Option<Said> {
        let archive = &self.surroundings.archive;
        let session = chat.session.as_str();
        let mut asked: FuturesUnordered<_> = accounts
            .into_iter()
            .map(|account| async move {
                let sees = chat_id(account) == chat.instance
                    || archive.sees(account, session).await.unwrap_or(true);
                let open = match whose {
                    _ if !sees => Ok(false),
                    Whose::Anyones => archive.is_open_in(account, session).await,
                    Whose::ClaudeDesktops => archive.is_open_in_desktop(account, session).await,
                };
                (account, open)
            })
            .collect();
        let mut unsaid = None;
        while let Some((account, open)) = asked.next().await {
            match open {
                Ok(true) => return Some(Said::Open(account)),
                Ok(false) => {}
                Err(_) => unsaid = Some(Said::Nothing(account)),
            }
        }
        unsaid
    }
}

#[cfg(test)]
#[path = "owners_open_tests.rs"]
mod open_tests;

#[cfg(test)]
mod tests {
    use super::*;

    fn account(n: u8) -> InstanceId {
        InstanceId::from(uuid::Uuid::from_bytes([n; 16]))
    }

    fn source(n: u8, folders: &[&str]) -> ListSource {
        ListSource {
            instance: account(n),
            folders: folders.iter().map(PathBuf::from).collect(),
            rules: cm_conversations::Rules::default(),
            linux_only: Vec::new(),
        }
    }

    #[test]
    fn the_account_that_runs_a_conversation_has_it_then_the_one_that_ran_it_then_its_origin() {
        let sharing = Sharing {
            accounts: vec![account(1), account(2), account(3)],
            started_by: Some(account(3)),
            up: vec![account(2)],
        };
        let running = Known {
            running: Some(account(2)),
            last_ran: Some(account(1)),
        };
        assert_eq!(sharing.owner(running), Some(account(2)));
        let ran = Known {
            running: None,
            last_ran: Some(account(1)),
        };
        assert_eq!(sharing.owner(ran), Some(account(1)));
        assert_eq!(
            sharing.owner(Known::default()),
            Some(account(3)),
            "its origin"
        );
        let elsewhere = Known {
            running: Some(account(9)),
            last_ran: Some(account(8)),
        };
        assert_eq!(
            sharing.owner(elsewhere),
            Some(account(3)),
            "only an account that sees it"
        );
        let plain = Sharing {
            started_by: None,
            ..sharing.clone()
        };
        assert_eq!(
            plain.owner(Known::default()),
            Some(account(2)),
            "one that runs"
        );
        let asleep = Sharing {
            up: Vec::new(),
            ..plain
        };
        assert_eq!(
            asleep.owner(Known::default()),
            Some(account(1)),
            "the oldest"
        );
        assert_eq!(Sharing::default().owner(Known::default()), None);
    }

    #[test]
    fn a_phone_prefers_an_account_signed_in_as_the_record_names() {
        let sharing = Sharing {
            accounts: vec![account(1), account(2), account(3)],
            started_by: Some(account(1)),
            up: vec![account(2), account(3)],
        };
        let ran = Known {
            running: None,
            last_ran: Some(account(1)),
        };
        assert_eq!(sharing.taker(ran, &[account(3)]), Some(account(3)));
        assert_eq!(
            sharing.taker(ran, &[account(2), account(3)]),
            Some(account(2)),
            "the first whose Linux runs"
        );
        let ran_up = Known {
            running: None,
            last_ran: Some(account(3)),
        };
        assert_eq!(
            sharing.taker(ran_up, &[account(2), account(3)]),
            Some(account(3)),
            "the one that ran it last"
        );
        assert_eq!(
            sharing.taker(ran, &[]),
            sharing.owner(ran),
            "none signed in so: as listed"
        );
        assert_eq!(
            sharing.taker(ran, &[account(9)]),
            Some(account(1)),
            "only an account that sees it"
        );
        let running = Known {
            running: Some(account(2)),
            last_ran: None,
        };
        assert_eq!(sharing.taker(running, &[account(3)]), Some(account(2)));
        assert_eq!(Sharing::default().taker(ran, &[account(1)]), None);
    }

    #[test]
    fn a_folder_several_accounts_read_is_read_once_for_the_oldest() {
        let mut sources = vec![
            source(2, &["/lib/app", "/private/two"]),
            source(1, &["/lib/app", "/lib/web", "/private/one"]),
            source(3, &["/lib/web"]),
        ];
        let shared = share_out(&mut sources);
        let folders: Vec<Vec<String>> = sources
            .iter()
            .map(|source| {
                source
                    .folders
                    .iter()
                    .map(|folder| folder.to_string_lossy().into_owned())
                    .collect()
            })
            .collect();
        assert_eq!(
            folders,
            [
                vec!["/lib/app", "/lib/web", "/private/one"],
                vec!["/private/two"],
                vec![],
            ]
        );
        assert_eq!(shared.len(), 2);
        assert_eq!(shared[Path::new("/lib/app")], [account(1), account(2)]);
        assert_eq!(shared[Path::new("/lib/web")], [account(1), account(3)]);
    }

    #[test]
    fn the_accounts_that_see_a_conversation_are_those_of_the_folders_that_hold_it() {
        let dir = tempfile::tempdir().unwrap();
        let (app, web) = (dir.path().join("app"), dir.path().join("web"));
        std::fs::create_dir_all(&app).unwrap();
        std::fs::create_dir_all(&web).unwrap();
        let both = "0f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
        let one = "1f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
        std::fs::write(app.join(format!("{both}.jsonl")), "").unwrap();
        std::fs::write(web.join(format!("{both}.jsonl")), "").unwrap();
        std::fs::create_dir(web.join(format!("{one}.jsonl"))).unwrap();
        let shared = HashMap::from([
            (app, vec![account(2), account(1)]),
            (web, vec![account(3), account(1)]),
        ]);
        let found = sharers(&shared, [both, one]);
        assert_eq!(found[both], [account(1), account(2), account(3)]);
        assert!(!found.contains_key(one), "only a plain file is a record");
    }
}
