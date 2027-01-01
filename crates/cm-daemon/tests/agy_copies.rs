//! What an export says of agy, against an in-process daemon: what is asked first, what stops it,
//! and what a window that knows no Antigravity hears instead.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::Arc;

use cm_model::InstanceId;
use cm_proto::{
    ApiError, ClientHello, ClientKind, ErrorCode, Frame, FrameCodec, Hello, PROTOCOL_VERSION,
    Request, ServerHello, ServerMessage,
};
use common::canonical;
use common::codex::{start, stop};
use common::real::RealDaemon;
use futures::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::net::UnixStream;
use tokio_util::codec::Framed;

/// Two daemons of one process do not make archives at the same time.
static ARCHIVE_TEST: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// A stopped account with Claude alone, and the folder its copies go to.
struct Stopped {
    daemon: RealDaemon,
    id: InstanceId,
    folder: tempfile::TempDir,
}

impl Stopped {
    async fn new() -> Self {
        let (daemon, client, ids) = RealDaemon::with_ready_accounts(&["Work"]).await;
        let [id] = ids[..] else { panic!("{ids:?}") };
        start(&client, id).await;
        stop(&client, id).await;
        let folder = tempfile::tempdir().unwrap();
        Self { daemon, id, folder }
    }

    fn leave(&self, worktrees: u32, is_in_keyring: bool) {
        let mut os = self.daemon.hypervisor.os.lock().unwrap();
        (os.agy_worktrees, os.is_agy_in_keyring) = (worktrees, is_in_keyring);
    }

    /// The account had agy of ours once, which was taken out.
    fn had_agy(&self) {
        let rows = rusqlite::Connection::open(self.daemon.daemon.paths.state_db()).unwrap();
        let id = self.id.to_string();
        let once =
            "INSERT INTO provider_accounts (instance_id, provider) VALUES (?1, 'antigravity')";
        rows.execute(once, [id]).unwrap();
    }

    /// Why a window that greets like this gets no copy, the scripted Linux having no disk to copy;
    /// and how often one was made then.
    async fn export(&self, hello: &Value, agreed: Value) -> (ApiError, usize) {
        let copies = || {
            let hypervisor = Arc::clone(&self.daemon.hypervisor);
            hypervisor.os.lock().unwrap().archive_copier_runs(false)
        };
        let before = copies();
        let path = canonical(self.folder.path()).join("work.cmaccount");
        let mut params = json!({
            "instanceId": self.id, "path": path, "password": "portable account password",
            "overwrite": false, "withoutBrowser": false,
        });
        for (name, is_so) in agreed.as_object().unwrap() {
            params[name] = is_so.clone();
        }
        let stream = UnixStream::connect(self.daemon.daemon.paths.socket()).await;
        let mut window = Framed::new(stream.unwrap(), FrameCodec::new());
        window.send(Frame::control(hello).unwrap()).await.unwrap();
        let reply = window.next().await.unwrap().unwrap();
        let reply = reply.decode_control::<ServerHello>().unwrap().unwrap();
        assert!(matches!(reply, ServerHello::Welcome(_)), "{reply:?}");
        let request = Request {
            id: 1,
            method: "account.archive.create".into(),
            params,
        };
        window
            .send(Frame::control(&request).unwrap())
            .await
            .unwrap();
        loop {
            let frame = window.next().await.unwrap().unwrap();
            let message = frame.decode_control::<ServerMessage>().unwrap().unwrap();
            if let ServerMessage::Response(response) = message {
                let refused = response.into_result().unwrap_err();
                return (refused, copies() - before);
            }
        }
    }
}

fn older() -> Value {
    json!({"hello": { "protocol": PROTOCOL_VERSION, "client": "gui", "version": "0.1.73" }})
}

fn now() -> Value {
    json!(ClientHello::Hello(Hello::new(ClientKind::Gui)))
}

#[tokio::test]
async fn where_the_app_never_put_an_agy_only_its_sign_in_is_mentioned_and_nothing_stops_a_copy() {
    let _archive_test = ARCHIVE_TEST.lock().await;
    let account = Stopped::new().await;
    account.leave(2, true);
    let (said, copies) = account.export(&now(), json!({})).await;
    assert_eq!(said.code, ErrorCode::ProviderSignInGoesAlong, "{said}");
    assert_eq!(said.param("provider"), Some("Antigravity"));
    assert_eq!(copies, 0);

    let agreed = json!({ "withAntigravitySignIn": true });
    for (window, agreed) in [(now(), agreed), (older(), json!({}))] {
        let (failed, copies) = account.export(&window, agreed).await;
        assert_eq!(copies, 1, "{window}: {failed}");
    }
    account.leave(2, false);
    let (failed, copies) = account.export(&now(), json!({})).await;
    assert_eq!(copies, 1, "there is nothing to say: {failed}");
    account.daemon.stop().await;
}

#[tokio::test]
async fn an_older_window_can_read_why_what_is_left_of_ours_stops_a_copy() {
    let _archive_test = ARCHIVE_TEST.lock().await;
    let account = Stopped::new().await;
    account.had_agy();
    for (worktrees, is_in_keyring, code, why) in [
        (
            2,
            false,
            ErrorCode::ProviderWorktreesLeftOut,
            "a copy leaves 2 of agy's worktrees behind",
        ),
        (
            0,
            true,
            ErrorCode::ProviderSignInInKeyring,
            "agy keeps its sign-in in the account's keyring",
        ),
    ] {
        account.leave(worktrees, is_in_keyring);
        let (said, copies) = account.export(&now(), json!({})).await;
        assert_eq!((said.code, copies), (code, 0), "{said}");
        let (said, copies) = account.export(&older(), json!({})).await;
        assert_eq!(said.code, ErrorCode::AccountArchiveUnsupported, "{said}");
        assert_eq!((&*said.message, copies), (why, 0));
    }
    let agreed = json!({ "withoutAntigravityWorktrees": true });
    account.leave(2, false);
    let (failed, copies) = account.export(&now(), agreed).await;
    assert_eq!(copies, 1, "{failed}");
    account.daemon.stop().await;
}
