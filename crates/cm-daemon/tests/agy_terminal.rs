//! An account's agy in a terminal, against an in-process daemon with the simulated runtime: its
//! own program waits until it is installed, and one conversation is open in one place at a time.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

#[path = "agy_terminal/beside_chat.rs"]
mod beside_chat;

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use cm_client::{Session, SessionEvent, attach};
use cm_daemon::testing::{AgyOpen, AgyTalk};
use cm_instance::AgyError;
use cm_model::Provider;
use cm_proto::{
    ApiError, AttachParams, AttachTerminal, BootPhase, ConversationDeleted, DeleteConversation,
    ErrorCode, Event, ExitStatus, Frame, FrameCodec, InstanceState, PROTOCOL_VERSION, Program,
    Request, SessionKind, StreamEvent, TerminalEnv, method,
};
use common::agy::Work;
use common::codex::{create_with, status, target, window};
use common::{TestDaemon, eventually, fast_timing, project_dir, share};
use futures::{SinkExt, StreamExt};
use serde_json::json;
use tempfile::TempDir;
use tokio::net::UnixStream;
use tokio_util::codec::Framed;

const FIRST: &str = "0b7c6f2e-8d1a-4c3b-9e5f-1a2b3c4d5e6f";
const SECOND: &str = "5d2f8a90-3c1b-4e7d-a6f8-9b0c1d2e3f4a";
const BY_HAND: AgyOpen = AgyOpen {
    in_terminal: true,
    elsewhere: false,
};
const BY_ANOTHER: AgyOpen = AgyOpen {
    in_terminal: false,
    elsewhere: true,
};

/// The daemon waits for the app's own to end, and to be gone from Linux, before it refuses.
const ANSWERS_WITHIN: Duration = Duration::from_secs(45);

struct Terminal {
    session: Session,
    phases: Vec<BootPhase>,
}

/// Opens `agy` with these arguments; resolves once it runs, or was refused.
async fn open(work: &Work, folder: &TempDir, args: &[&str]) -> Result<Terminal, ApiError> {
    open_over(work, folder, args, false).await
}

fn asking_for(work: &Work, folder: &TempDir, args: &[&str]) -> AttachTerminal {
    let args = args.iter().map(|arg| (*arg).to_owned());
    let argv = std::iter::once("agy".to_owned()).chain(args).collect();
    AttachParams {
        instance: work.id.to_string(),
        program: Program::Shell { argv: Some(argv) },
        cwd: folder.path().to_str().unwrap().into(),
        tty: None,
        env: TerminalEnv::default(),
        origin: "ttys003".into(),
        clipboard: false,
        sub_session: false,
    }
    .into()
}

/// The same where the person agreed, with `stops_work`, that the app's own work on it ends.
async fn open_over(
    work: &Work,
    folder: &TempDir,
    args: &[&str],
    stops_work: bool,
) -> Result<Terminal, ApiError> {
    let params = AttachTerminal {
        stops_work,
        ..asking_for(work, folder, args)
    };
    until_open(attach(&work.daemon.options(), params).await?).await
}

async fn until_open(mut session: Session) -> Result<Terminal, ApiError> {
    let mut phases = Vec::new();
    loop {
        match next(&mut session).await {
            SessionEvent::Progress(phase) => phases.push(phase),
            SessionEvent::Ready => return Ok(Terminal { session, phases }),
            SessionEvent::Failed(error) => return Err(error),
            _ => {}
        }
    }
}

async fn next(session: &mut Session) -> SessionEvent {
    let event = tokio::time::timeout(ANSWERS_WITHIN, session.next_event()).await;
    event.unwrap().unwrap()
}

impl Terminal {
    /// What it says until it ends by itself.
    async fn until_its_end(mut self) -> (String, ExitStatus) {
        let mut said = Vec::new();
        loop {
            match next(&mut self.session).await {
                SessionEvent::Stdout(bytes) | SessionEvent::Stderr(bytes) => said.extend(bytes),
                SessionEvent::Exit(status) => return (String::from_utf8(said).unwrap(), status),
                SessionEvent::Failed(error) => panic!("{error}"),
                _ => {}
            }
        }
    }
}

async fn with_folder(work: Work) -> (Work, TempDir) {
    let folder = project_dir();
    share(&work.window, folder.path(), work.id).await;
    (work, folder)
}

/// The account runs with agy, which has both conversations, and the app has listed them.
async fn with_conversations() -> (Work, TempDir) {
    let (work, folder) = with_folder(Work::with_key().await).await;
    for id in [FIRST, SECOND] {
        work.guest().put_conversation(AgyTalk {
            id: id.into(),
            cwd: folder.path().to_str().unwrap().into(),
            // One that nobody spoke in is in no list.
            words: Some("Fix the login page".into()),
            ..AgyTalk::default()
        });
    }
    eventually(|| async {
        let index = work
            .window
            .call::<method::ConversationsIndex>(target(work.id));
        index.await.unwrap().conversations.len() == 2
    })
    .await;
    (work, folder)
}

fn place(refused: Result<Terminal, ApiError>) -> String {
    let Err(error) = refused else {
        panic!("it opened");
    };
    assert_eq!(error.code, ErrorCode::ConversationInUse, "{error}");
    assert_eq!(error.param("provider"), Some("Antigravity"));
    error.param("place").unwrap().to_owned()
}

#[tokio::test]
async fn it_waits_until_agy_is_installed_and_is_no_session_of_claudes() {
    for has in [
        &[Provider::Antigravity][..],
        &[Provider::Claude, Provider::Antigravity][..],
    ] {
        // Slow enough for the installation to be seen.
        let timing = cm_daemon::Timing {
            fake_step: Duration::from_millis(100),
            ..fast_timing()
        };
        let daemon = TestDaemon::start_with_timing(timing).await;
        let window = window(&daemon).await;
        let id = create_with(&window, "Work", has).await;
        let (work, folder) = with_folder(Work { daemon, window, id }).await;
        let mut events = work.window.subscribe(None).await.unwrap();
        let first = open(&work, &folder, &["--version"]).await.unwrap();
        let last = &first.phases[first.phases.len() - 2..];
        let expected = [BootPhase::ConnectingFolders, BootPhase::FirstTimeSetup];
        assert_eq!(last, expected, "{has:?}");
        let (said, end) = first.until_its_end().await;
        assert_eq!(
            (said.as_str(), end),
            ("fake agy --version\n", ExitStatus::Code(0))
        );
        let opened = common::next_event(&mut events, |event| {
            matches!(event, Event::SessionOpened(_))
        });
        let Event::SessionOpened(session) = opened.await else {
            unreachable!();
        };
        assert_eq!(session.kind, SessionKind::Shell);
        assert_eq!(session.provider, Some(Provider::Antigravity));
        let again = open(&work, &folder, &[]).await.unwrap();
        assert_eq!(again.phases, []);
        work.daemon.stop().await;
    }
}

#[tokio::test]
async fn where_an_account_has_none_agy_is_a_command_like_any_other() {
    let work = Work::having(&[Provider::Claude, Provider::Codex]).await;
    let (work, folder) = with_folder(work).await;
    let opened = open(&work, &folder, &["--conversation", FIRST]).await;
    let (said, end) = opened.unwrap().until_its_end().await;
    assert_eq!(end, ExitStatus::Code(127));
    assert!(said.contains("agy: command not found"), "{said}");
    work.daemon.stop().await;
}

#[tokio::test]
async fn one_conversation_is_open_in_one_terminal_until_that_is_over() {
    let (work, folder) = with_conversations().await;
    let first = open(&work, &folder, &["--conversation", FIRST])
        .await
        .unwrap();
    let inline = format!("--conversation={FIRST}");
    for args in [&["--conversation", FIRST][..], &[inline.as_str()][..]] {
        assert_eq!(
            place(open(&work, &folder, args).await),
            "terminal",
            "{args:?}"
        );
    }
    // Another one, and one without a name, are none of its business.
    let second = open(&work, &folder, &["--conversation", SECOND]).await;
    let new = open(&work, &folder, &[]).await.unwrap();
    assert_eq!(new.until_its_end().await.0, "fake agy\n");
    drop(second.unwrap());

    drop(first);
    let again = open(&work, &folder, &["--conversation", FIRST]).await;
    assert!(again.is_ok(), "{:?}", again.err());
    work.daemon.stop().await;
}

async fn delete(work: &Work) -> Result<ConversationDeleted, ApiError> {
    let asked = DeleteConversation {
        instance: work.id.to_string(),
        session: FIRST.into(),
        stop: true,
    };
    work.window.call::<method::ConversationsDelete>(asked).await
}

/// Its Linux may not know of the terminal yet.
#[tokio::test]
async fn one_that_a_terminal_has_is_not_deleted_under_it() {
    let (work, folder) = with_conversations().await;
    let args = ["--conversation", FIRST];
    let terminal = open(&work, &folder, &args).await.unwrap();
    let refused = delete(&work).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::ConversationInUse, "{refused}");
    assert_eq!(refused.param("place"), Some("terminal"));
    assert_eq!(work.guest().conversations(), [FIRST, SECOND]);

    drop(terminal);
    delete(&work).await.unwrap();
    assert_eq!(work.guest().conversations(), [SECOND]);
    work.daemon.stop().await;
}

/// What was said there is read in first. A long one takes longer than a terminal has to close.
#[tokio::test]
async fn one_that_just_closed_is_waited_for_and_holds_up_nothing_else() {
    let (work, folder) = with_conversations().await;
    let args = ["--conversation", FIRST];
    let first = open(&work, &folder, &args).await.unwrap();
    work.guest().slow_reading(Duration::from_secs(6));
    drop(first);
    let is_open = AtomicBool::new(false);
    let next = async {
        let next = open(&work, &folder, &args).await;
        is_open.store(true, Ordering::Relaxed);
        next
    };
    let others = async {
        let second = open(&work, &folder, &["--conversation", SECOND]).await;
        assert!(second.is_ok(), "{:?}", second.err());
        assert!(!is_open.load(Ordering::Relaxed), "nothing took its time");
    };
    let (next, ()) = tokio::join!(next, others);
    assert!(next.is_ok(), "{:?}", next.err());

    drop(next);
    let is_gone = AtomicBool::new(false);
    let deleted = async {
        let deleted = delete(&work).await;
        is_gone.store(true, Ordering::Relaxed);
        deleted
    };
    // Over the same connection.
    let others = async {
        status(&work.window, work.id).await;
        assert!(!is_gone.load(Ordering::Relaxed), "nothing took its time");
    };
    let (deleted, ()) = tokio::join!(deleted, others);
    deleted.unwrap();
    assert_eq!(work.guest().conversations(), [SECOND]);
    work.daemon.stop().await;
}

/// Also one that nobody opened through the app, which only its Linux knows of.
#[tokio::test]
async fn one_somebody_has_open_already_is_waited_for_and_then_refused() {
    let (work, folder) = with_conversations().await;
    work.guest().open_conversation(FIRST, BY_HAND);
    let refused = open(&work, &folder, &["--conversation", FIRST]).await;
    assert_eq!(place(refused), "terminal");

    for open_there in [BY_HAND, BY_ANOTHER] {
        work.guest().open_conversation(FIRST, open_there);
        let closes = async {
            tokio::time::sleep(Duration::from_secs(1)).await;
            work.guest().open_conversation(FIRST, AgyOpen::default());
        };
        let args = ["--conversation", FIRST];
        let (opened, ()) = tokio::join!(open(&work, &folder, &args), closes);
        assert!(opened.is_ok(), "{open_there:?}: {:?}", opened.err());
    }
    work.daemon.stop().await;
}

/// It opens the terminal of an account that sleeps, whose Linux nobody can have asked.
#[tokio::test]
async fn one_of_an_account_that_does_not_run_starts_it() {
    let work = Work::having(&[Provider::Antigravity]).await;
    let (work, folder) = with_folder(work).await;
    let opened = open(&work, &folder, &["--conversation", FIRST]).await;
    assert!(opened.is_ok(), "{:?}", opened.err());
    let shown = status(&work.window, work.id).await;
    assert_eq!(shown.state, InstanceState::Running);
    work.daemon.stop().await;
}

/// How opening `agy` fails for a `cm` from before Antigravity, which reads the answers itself.
async fn refused_of_old(work: &Work, folder: &TempDir) -> ApiError {
    let stream = UnixStream::connect(work.daemon.paths.socket()).await;
    let mut old = Framed::new(stream.unwrap(), FrameCodec::new());
    let hello = json!({"hello": {
        "protocol": PROTOCOL_VERSION, "client": "cli", "version": "0.1.73",
    }});
    old.send(Frame::control(&hello).unwrap()).await.unwrap();
    let request = Request {
        id: 1,
        method: "terminal.attach".into(),
        params: serde_json::to_value(asking_for(work, folder, &[])).unwrap(),
    };
    old.send(Frame::control(&request).unwrap()).await.unwrap();
    loop {
        let frame = tokio::time::timeout(common::WAIT, old.next()).await;
        let frame = frame.unwrap().unwrap().unwrap();
        if let Some(Ok(StreamEvent::Error(error))) = frame.decode_control() {
            return error;
        }
    }
}

#[tokio::test]
async fn where_it_cannot_be_installed_an_older_cm_hears_so_in_a_code_it_can_read() {
    let work = Work::having(&[Provider::Claude, Provider::Antigravity]).await;
    let trouble = AgyError::NotInstalled("no room".into());
    work.guest().trouble(Some(trouble));
    let (work, folder) = with_folder(work).await;
    let now = open(&work, &folder, &[]).await.err().unwrap();
    assert_eq!(now.code, ErrorCode::ProviderNotInstalled, "{now}");
    let old = refused_of_old(&work, &folder).await;
    assert_eq!(old.code, ErrorCode::Unavailable, "{old}");
    assert_eq!((old.message, old.params), (now.message, now.params));
    work.daemon.stop().await;
}
