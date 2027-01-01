//! What becomes of an account's conversations with agy once Google suspended whoever is signed in,
//! or somebody signs out: they end, for nothing may go to Google any more. Claude's go on.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use cm_client::{ConnectOptions, HeldSession, start_held};
use cm_daemon::testing::AgyHeard;
use cm_model::Provider;
use cm_proto::{
    AttachParams, ChatHostQuery, ChatHostRole, ChatHostSlot, ChatHostState, ChatRecord, ClientKind,
    NewChatHost, Program, ProviderProblem, TerminalEnv, method,
};
use common::agy::{AGY, Work, ZOE};
use common::{eventually, project_dir, share};
use serde_json::json;
use tempfile::TempDir;

/// Opens a conversation with `provider`, whose relay a shell plays: it says nothing and waits.
async fn talk(work: &Work, provider: Provider, folder: &TempDir) -> (String, HeldSession) {
    let cwd = folder.path().to_str().unwrap().to_owned();
    let new = NewChatHost {
        instance: work.id.to_string(),
        cwd: cwd.clone(),
        record: ChatRecord(json!({ "v": 1, "tab": provider.name() })),
        provider: Some(provider),
    };
    let host = work.window.call::<method::ChatHostCreate>(new).await;
    let host = host.unwrap().id;
    let relay = AttachParams {
        instance: work.id.to_string(),
        program: Program::Shell {
            argv: Some(["sh", "-c", "exec sleep 60"].map(str::to_owned).into()),
        },
        cwd,
        tty: None,
        env: TerminalEnv::default(),
        origin: "test".into(),
        clipboard: false,
        sub_session: false,
    };
    let slot = ChatHostSlot {
        id: host.clone(),
        role: ChatHostRole::Bridge,
    };
    let options = ConnectOptions::existing(ClientKind::Gui, work.daemon.paths.socket());
    let relay = start_held(&options, relay, slot).await.unwrap();
    (host, relay)
}

async fn state(work: &Work, host: &str) -> ChatHostState {
    let every = ChatHostQuery::default();
    let hosts = work.window.call::<method::ChatHostList>(every).await;
    let mut hosts = hosts.unwrap().into_iter();
    hosts.find(|shown| shown.id == host).unwrap().state
}

/// An account with one conversation with each of its two.
struct Talks {
    work: Work,
    with_agy: (String, HeldSession),
    with_claude: (String, HeldSession),
    _folder: TempDir,
}

impl Talks {
    async fn new() -> Self {
        let work = Work::signed_in(ZOE).await;
        let folder = project_dir();
        share(&work.window, folder.path(), work.id).await;
        let with_agy = talk(&work, AGY, &folder).await;
        let with_claude = talk(&work, Provider::Claude, &folder).await;
        for (host, _) in [&with_agy, &with_claude] {
            assert_eq!(state(&work, host).await, ChatHostState::Live);
        }
        Self {
            work,
            with_agy,
            with_claude,
            _folder: folder,
        }
    }

    async fn only_the_one_with_agy_ends(self) {
        let is_over = || async {
            let state = state(&self.work, &self.with_agy.0).await;
            matches!(state, ChatHostState::Ended { .. })
        };
        eventually(is_over).await;
        let other = state(&self.work, &self.with_claude.0).await;
        assert_eq!(other, ChatHostState::Live);
        self.work.daemon.stop().await;
    }
}

#[tokio::test]
async fn those_of_an_account_google_suspended_end() {
    let talks = Talks::new().await;
    talks
        .work
        .hear(AgyHeard::Problem(ProviderProblem::Suspended {
            words: "This service has been disabled in this account.".into(),
            appeal_page: None,
            at: jiff::Timestamp::UNIX_EPOCH,
        }));
    talks.only_the_one_with_agy_ends().await;
}

/// It is over by the time the sign-out is: a program that still runs could keep the sign-in.
#[tokio::test]
async fn those_of_an_account_somebody_signs_out_of_end_first() {
    let talks = Talks::new().await;
    talks.work.ask::<method::ProviderSignOut>().await.unwrap();
    let state = state(&talks.work, &talks.with_agy.0).await;
    assert!(matches!(state, ChatHostState::Ended { .. }));
    talks.only_the_one_with_agy_ends().await;
}

/// Trouble that passes ends nothing.
#[tokio::test]
async fn those_of_an_account_that_merely_waits_go_on() {
    let talks = Talks::new().await;
    talks.work.hear(AgyHeard::Worked);
    let state = state(&talks.work, &talks.with_agy.0).await;
    assert_eq!(state, ChatHostState::Live);
    talks.work.daemon.stop().await;
}
