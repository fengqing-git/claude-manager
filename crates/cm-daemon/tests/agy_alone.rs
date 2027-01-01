//! An account that has agy, alone or beside the others, against an in-process daemon with the
//! simulated runtime: it goes all the way by its own name, with agy alone nothing about Claude or
//! Codex is asked of it, and what is kept here of its conversations goes with it.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use cm_client::{Client, attach, open_desktop_app};
use cm_daemon::testing;
use cm_model::Provider::{Antigravity, Claude, Codex};
use cm_model::{InstanceId, Provider};
use cm_proto::method::{self, Unary};
use cm_proto::{
    ApiError, AttachParams, AuthorizeEngine, ClaudeEngine, DeleteInstance, DesktopApp, ErrorCode,
    InstallShortcuts, InstancePatch, InstanceState, InstanceTarget, Program, SetupState, SetupStep,
    TerminalEnv, UpdateInstance,
};
use common::agy::{KEY, Work, agy, by_key, with_key};
use common::codex::{create_with, start, status, stop, target, view, window};
use common::{TestDaemon, backup, project_dir, share};

const TALK: &str = "0b7c6f2e-8d1a-4c3b-9e5f-1a2b3c4d5e6f";

async fn refused<M: Unary>(client: &Client, params: M::Params) -> ApiError {
    match client.call::<M>(params).await {
        Ok(_) => panic!("{} was carried out", M::NAME),
        Err(error) => error,
    }
}

fn deletion(id: InstanceId, confirm: &str) -> DeleteInstance {
    DeleteInstance {
        id,
        confirm: confirm.into(),
        delete_proxy: false,
    }
}

async fn commands(window: &Client, id: InstanceId) -> Vec<String> {
    let installed = window.call::<method::ShortcutsStatus>(()).await.unwrap();
    let all = installed.commands.into_iter();
    let own = all.filter(|command| command.instance == Some(id));
    own.map(|command| command.name).collect()
}

/// Every kind of account but those without agy (`codex_alone`): made, found by each of its
/// commands, started, opened in a terminal and over SSH, renamed, backed up, stopped and deleted.
#[tokio::test]
async fn every_kind_goes_all_the_way_by_its_own_name() {
    let daemon = TestDaemon::start().await;
    std::fs::write(daemon.home().join(".zshrc"), "").unwrap();
    let window = window(&daemon).await;
    let install = InstallShortcuts {
        dir: None,
        add_to_path: false,
    };
    let installed = window.call::<method::ShortcutsInstall>(install).await;
    installed.unwrap();
    let files = tempfile::tempdir().unwrap();
    let folder = project_dir();
    let kinds: [(&[Provider], &[&str]); 4] = [
        (&[Antigravity], &["agy1"]),
        (&[Claude, Antigravity], &["claude2", "agy2"]),
        (&[Codex, Antigravity], &["codex3", "agy3"]),
        (
            &[Claude, Codex, Antigravity],
            &["claude4", "codex4", "agy4"],
        ),
    ];
    for (has, own) in kinds {
        let shown = own[0];
        let id = create_with(&window, &format!("New {shown}"), has).await;
        for command in own {
            let instance = (*command).to_owned();
            let asked = InstanceTarget { instance };
            let found = window.call::<method::InstanceGet>(asked).await.unwrap();
            assert_eq!(found.instance.id, id, "{command}");
        }
        assert_eq!(commands(&window, id).await, own);
        let hosts = window.call::<method::SshList>(()).await.unwrap();
        let host = hosts.iter().find(|host| host.instance_id == id).unwrap();
        assert_eq!(host.command, format!("ssh {shown}-dev"));

        share(&window, folder.path(), id).await;
        let shell = AttachParams {
            instance: shown.into(),
            program: Program::Shell { argv: None },
            cwd: folder.path().to_str().unwrap().into(),
            tty: None,
            env: TerminalEnv::default(),
            origin: "test".into(),
            clipboard: false,
            sub_session: false,
        };
        // A terminal starts it as well.
        let terminal = attach(&daemon.options(), shell).await.unwrap();
        start(&window, id).await;
        let running = status(&window, id).await;
        assert_eq!(running.state, InstanceState::Running);
        assert_eq!(running.codex.is_some(), has.contains(&Codex), "{shown}");
        assert!(agy(&window, id).await.is_some(), "{shown}");
        drop(terminal);

        let name = format!("Old {shown}");
        let patch = InstancePatch {
            name: Some(name.clone()),
            ..InstancePatch::default()
        };
        let rename = UpdateInstance { id, patch };
        let renamed = window.call::<method::InstanceUpdate>(rename).await;
        assert_eq!(renamed.unwrap().instance.command(), shown);
        let file = files.path().join(format!("{shown}.cmbackup"));
        backup::create(&window, &file).await.unwrap();
        let version = &backup::decrypt(&file, backup::PASSWORD)["version"];
        let expected = match (has.contains(&Claude), has.contains(&Codex)) {
            (true, _) => 1,
            (false, true) => 5,
            (false, false) => 6,
        };
        assert_eq!(version, expected, "{shown}: which App can read it");
        let read = backup::inspect(&window, &file, backup::PASSWORD).await;
        let accounts = read.unwrap().accounts;
        let kept = accounts
            .iter()
            .find(|account| account.name.as_str() == name);
        let kept = kept.unwrap();
        let kept = [kept.has_claude, kept.has_codex, kept.has_antigravity];
        assert_eq!(kept, Provider::ALL.map(|provider| has.contains(&provider)));

        stop(&window, id).await;
        assert_eq!(status(&window, id).await.state, InstanceState::Stopped);
        for other in ["claude9", "agy9"] {
            let mistyped = refused::<method::InstanceDelete>(&window, deletion(id, other)).await;
            assert_eq!(mistyped.code, ErrorCode::ConfirmationMismatch);
            assert_eq!(mistyped.param("expected"), Some(shown));
        }
        let deleted = window.call::<method::InstanceDelete>(deletion(id, shown));
        deleted.await.unwrap();
        assert_eq!(commands(&window, id).await, [""; 0]);
    }
    let left = window.call::<method::InstanceList>(()).await.unwrap();
    assert!(left.is_empty());
    daemon.stop().await;
}

#[tokio::test]
async fn with_agy_alone_nobody_asks_for_a_sign_in_to_claude_or_codex() {
    let work = Work::having(&[Antigravity]).await;
    let folder = project_dir();
    share(&work.window, folder.path(), work.id).await;
    let instance = || work.id.to_string();
    for is_running in [false, true] {
        if is_running {
            start(&work.window, work.id).await;
        }
        let authorize = AuthorizeEngine {
            instance: instance(),
            engine: ClaudeEngine::Cli,
            is_sso: false,
        };
        let claude = AttachParams {
            instance: instance(),
            program: Program::Claude { args: Vec::new() },
            cwd: folder.path().to_str().unwrap().into(),
            tty: None,
            env: TerminalEnv::default(),
            origin: "test".into(),
            clipboard: false,
            sub_session: false,
        };
        let options = work.daemon.options();
        let desktop = open_desktop_app(&options, &instance(), DesktopApp::Claude).await;
        let about_claude = [
            refused::<method::EngineAuthorize>(&work.window, authorize).await,
            refused::<method::EngineRefresh>(&work.window, target(work.id)).await,
            refused::<method::InstructionsGet>(&work.window, target(work.id)).await,
            attach(&options, claude).await.err().unwrap(),
            desktop.err().unwrap(),
        ];
        for error in about_claude {
            assert_eq!(error.code, ErrorCode::ProviderMissing, "{error}");
            assert_eq!(error.param("provider"), Some("Claude"));
        }
        let codex = refused::<method::CodexRefresh>(&work.window, target(work.id)).await;
        assert_eq!(codex.code, ErrorCode::ProviderMissing, "{codex}");
        assert_eq!(codex.param("provider"), Some("Codex"));
        let expected = if is_running {
            InstanceState::Running
        } else {
            InstanceState::Stopped
        };
        let shown = status(&work.window, work.id).await;
        assert_eq!(shown.state, expected);
        assert_eq!((shown.engines, shown.signed_in_as), (None, None));
        // Linux itself has its first-time setup, whoever is in it.
        let is_claude_installed = matches!(
            shown.setup,
            Some(SetupState::Running {
                step: SetupStep::ClaudeCode,
                ..
            })
        );
        assert!(
            shown.codex.is_none() && !is_claude_installed,
            "nothing of theirs is set up"
        );
    }
    let made = view(&work.window, work.id).await.instance;
    assert_eq!(made.claude_version, None);
    work.sign_in(with_key(KEY, None)).await.unwrap();
    assert_eq!(work.agy().await.sign_in, by_key(None));
    work.ready().await.unwrap();
    work.daemon.stop().await;
}

/// The rows go last: one that is cut off before them changed nothing, and is done again.
#[tokio::test]
async fn what_is_kept_here_goes_with_the_account_also_where_that_was_cut_off_before() {
    let work = Work::having(&[Antigravity]).await;
    let data = work.daemon.paths.data_dir();
    testing::put_agy_copy(data, work.id, TALK).await.unwrap();
    let kept = || async { testing::agy_copies(data, work.id).await.unwrap() };
    let before = (vec![TALK.to_owned()], 1);
    assert_eq!(kept().await, before);

    let rows = rusqlite::Connection::open(work.daemon.paths.state_db()).unwrap();
    rows.execute_batch(
        "CREATE TRIGGER cut_off BEFORE DELETE ON instances
         BEGIN SELECT RAISE(ABORT, 'cut off'); END",
    )
    .unwrap();
    refused::<method::InstanceDelete>(&work.window, deletion(work.id, "agy1")).await;
    assert_eq!(kept().await, before);
    start(&work.window, work.id).await;
    stop(&work.window, work.id).await;

    rows.execute_batch("DROP TRIGGER cut_off").unwrap();
    let deleted = work
        .window
        .call::<method::InstanceDelete>(deletion(work.id, "agy1"));
    deleted.await.unwrap();
    assert_eq!(kept().await, (Vec::new(), 0));
    assert!(!work.daemon.paths.instance_dir(work.id).exists());
    for table in ["provider_accounts", "provider_conversations"] {
        let left = rows.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
            row.get::<_, i64>(0)
        });
        assert_eq!(left.unwrap(), 0, "{table}");
    }
    work.daemon.stop().await;
}
