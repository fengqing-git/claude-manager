//! A host the daemon runs, with roles reserved by hand, for the tests of what follows its tap.

use std::sync::Arc;

use bytes::Bytes;
use cm_model::{InstanceId, Preferences};
use cm_proto::chat::ChatRef;
use cm_proto::{ApiError, ChatHostRole, ChatRecord};
use serde_json::json;
use tokio::sync::watch;

use super::super::host::{Host, Surroundings};
use super::super::lifecycle::{NewLog, Outcome, Reservation};
use super::super::line_log::LineLog;
use super::super::roles::RoleLog;
use super::super::screen::TerminalSize;
use super::super::store::Saved;
use super::super::terminal_log::TerminalLog;
use crate::events::EventBus;

pub(crate) struct HostFixture {
    pub(crate) host: Arc<Host>,
    _preferences: watch::Sender<Preferences>,
    _dir: tempfile::TempDir,
}

pub(crate) fn host() -> HostFixture {
    let dir = tempfile::TempDir::new().unwrap();
    let (preferences, receiver) = watch::channel(Preferences::default());
    let saved = Saved::new(
        crate::chat_host::limits::new_id(),
        InstanceId::generate(),
        "/Users/someone/app".into(),
        "0.1.41".into(),
        ChatRecord(json!({"v": 1})),
    );
    let host = Arc::new(Host::new(
        saved,
        None,
        Vec::new(),
        Surroundings {
            folder: dir.path().join("chats"),
            run_folder: dir.path().join("run"),
            events: EventBus::new(),
            preferences: receiver,
            signals: crate::chat_host::signals::Signals::new(),
        },
    ));
    let chat = ChatRef {
        instance: cm_proto::chat::InstanceId::from(host.instance.as_uuid()),
        session: "0f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b".into(),
    };
    host.adopt(chat).unwrap();
    HostFixture {
        host,
        _preferences: preferences,
        _dir: dir,
    }
}

fn reserve(host: &Host, role: ChatHostRole, log: NewLog) -> u64 {
    let reserved = host
        .reserve(Reservation {
            role,
            log,
            clipboard: false,
            accepts_images: false,
            viewer_id: None,
        })
        .unwrap();
    if let Some(file) = reserved.bridge {
        let folder = host.run_folder.join("bridge");
        *file.lock() = Some(LineLog::create(folder).unwrap());
    }
    assert!(host.running(role, reserved.generation));
    reserved.generation
}

pub(crate) fn bridge(host: &Host) -> u64 {
    reserve(host, ChatHostRole::Bridge, NewLog::Bridge)
}

/// The bridge printed `lines`, as its keeper records them.
pub(crate) fn print_lines(host: &Host, generation: u64, lines: &[String]) {
    let file = host.bridge_file(generation).unwrap();
    let bytes: Vec<u8> = lines
        .iter()
        .flat_map(|line| format!("{line}\n").into_bytes())
        .collect();
    let (lines, kept) = {
        let mut log = file.lock();
        let log = log.as_mut().unwrap();
        let lines = log.append(&bytes).unwrap();
        (lines, (log.first(), log.next()))
    };
    host.bridge_lines(generation, lines, kept, Vec::new());
}

pub(crate) fn terminal(host: &Host, cols: u16, rows: u16) -> u64 {
    let log = TerminalLog::new(TerminalSize::new(cols, rows).unwrap());
    reserve(
        host,
        ChatHostRole::Terminal,
        NewLog::Terminal(Box::new(log)),
    )
}

/// Its terminal's program could not start, for `error`.
pub(crate) fn fail_terminal(host: &Host, error: ApiError) {
    let generation = terminal(host, 80, 24);
    host.session_ended(
        ChatHostRole::Terminal,
        generation,
        Outcome::Failed(error),
        None,
    );
}

/// The terminal printed `bytes`, as its keeper records them.
pub(crate) fn print(host: &Host, generation: u64, bytes: &[u8]) {
    let _ = host.terminal_output(generation, &Bytes::copy_from_slice(bytes));
}

pub(crate) fn resize(host: &Host, generation: u64, cols: u16, rows: u16) {
    host.resize(generation, cm_proto::TtySize { cols, rows });
}

/// Where the terminal's log starts and ends now.
pub(crate) fn terminal_kept(host: &Host) -> (u64, u64) {
    let state = host.lock();
    match &state.terminal.as_ref().unwrap().log {
        RoleLog::Terminal(log) => (log.first(), log.next()),
        _ => unreachable!("a terminal's log"),
    }
}
