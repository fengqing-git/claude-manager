//! SSH access in tests: a stand-in for this computer's `ssh`, and a raw client for
//! `ssh.connect`, the stream a `ProxyCommand` would open.

use std::path::{Path, PathBuf};

use bytes::Bytes;
use cm_client::Client;
use cm_proto::{
    ApiError, ClientHello, ClientKind, Frame, FrameCodec, Hello, InstanceTarget, PROTOCOL_VERSION,
    Request, Response, ServerHello, SshAccess, StreamCommand, StreamEvent, method,
};
use futures::{SinkExt, StreamExt};
use tokio::net::UnixStream;
use tokio_util::codec::Framed;

use super::{TestDaemon, WAIT};

/// The name development builds give the first account, and the folder they own in `~/.ssh`.
pub const ALIAS: &str = "claude1-dev";
pub const MANAGED_FOLDER: &str = "claude-manager-dev.d";
pub const BLOCK: &str =
    "# >>> claude-manager >>>\nInclude claude-manager-dev.d/config\n# <<< claude-manager <<<\n";

/// Where `test_shortcuts` puts the stand-in `ssh` of the daemon in `root`.
pub fn program(root: &Path) -> PathBuf {
    root.join("app").join("ssh")
}

/// A stand-in for `/usr/bin/ssh`, which always reads the settings in the real home folder.
///
/// Asked for its settings (`-G`), it has the real `ssh` parse a copy of `<home>/.ssh/config`
/// whose `Include` names the managed folder under `home`; `-F` keeps the real `ssh` from
/// reading the user's or the system's settings. Asked to sign in, it succeeds unless
/// `<path>.fails` exists, whose text it then prints. `<path>.rejects` makes `-G` fail the
/// same way. Every call's arguments are appended to `<path>.log`.
pub fn install_fake_ssh(path: &Path, home: &Path) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let script = format!(
        r#"#!/bin/sh
home='{home}'
self='{path}'
printf '%s\n' "$*" >> "$self.log"
if [ "$1" = "-G" ]; then
    if [ -f "$self.rejects" ]; then
        cat "$self.rejects" >&2
        exit 255
    fi
    settings="$self.settings.$$"
    sed "s|^Include \(claude-manager[a-z.-]*\)/config\$|Include \"$home/.ssh/\1/config\"|" \
        "$home/.ssh/config" > "$settings" || exit 255
    /usr/bin/ssh -F "$settings" "$@"
    status=$?
    rm -f "$settings"
    exit $status
fi
if [ -f "$self.fails" ]; then
    cat "$self.fails" >&2
    exit 255
fi
exit 0
"#,
        home = home.display(),
        path = path.display(),
    );
    std::fs::write(path, script).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// The arguments of every call the stand-in got, one call per line.
pub fn calls(program: &Path) -> Vec<String> {
    let log = PathBuf::from(format!("{}.log", program.display()));
    std::fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

pub fn target(instance: &str) -> InstanceTarget {
    InstanceTarget {
        instance: instance.into(),
    }
}

pub async fn enable(client: &Client, instance: &str) -> Result<SshAccess, ApiError> {
    client.call::<method::SshEnable>(target(instance)).await
}

pub async fn disable(client: &Client, instance: &str) -> Result<SshAccess, ApiError> {
    client.call::<method::SshDisable>(target(instance)).await
}

/// What `ssh.list` says about the account named or numbered `instance`.
pub async fn access(client: &Client, alias: &str) -> SshAccess {
    client
        .call::<method::SshList>(())
        .await
        .unwrap()
        .into_iter()
        .find(|access| access.alias == alias)
        .unwrap()
}

/// How an `ssh.connect` stream ended.
#[derive(Debug, PartialEq, Eq)]
pub enum Ending {
    /// The daemon's last message.
    Said(StreamEvent),
    /// The connection closed without one.
    Closed,
}

/// One `ssh.connect` stream, spoken frame by frame.
pub struct SshStream {
    connection: Framed<UnixStream, FrameCodec>,
}

impl SshStream {
    /// Asks for a stream to `instance`; the error is the daemon's refusal.
    pub async fn open(daemon: &TestDaemon, instance: &str) -> Result<Self, ApiError> {
        let stream = UnixStream::connect(daemon.paths.socket()).await.unwrap();
        let mut connection = Framed::new(stream, FrameCodec::new());
        let hello = ClientHello::Hello(Hello {
            protocol: PROTOCOL_VERSION,
            client: ClientKind::Cli,
            version: "9.9.9".into(),
        });
        connection
            .send(Frame::control(&hello).unwrap())
            .await
            .unwrap();
        let welcome = connection.next().await.unwrap().unwrap();
        let welcome = welcome.decode_control::<ServerHello>().unwrap().unwrap();
        assert!(matches!(welcome, ServerHello::Welcome(_)));
        let request = Request {
            id: 1,
            method: "ssh.connect".into(),
            params: serde_json::json!({ "instance": instance }),
        };
        connection
            .send(Frame::control(&request).unwrap())
            .await
            .unwrap();
        let answer = tokio::time::timeout(WAIT, connection.next())
            .await
            .expect("the daemon answers ssh.connect")
            .unwrap()
            .unwrap();
        let answer = answer.decode_control::<Response>().unwrap().unwrap();
        let accepted = answer.into_result()?;
        assert_eq!(accepted, serde_json::json!({}));
        Ok(Self { connection })
    }

    pub async fn send(&mut self, bytes: &[u8]) {
        self.connection
            .send(Frame::Data(Bytes::copy_from_slice(bytes)))
            .await
            .unwrap();
    }

    /// No more input: Linux sees the end of the connection's input.
    pub async fn end_input(&mut self) {
        self.command(&StreamCommand::Eof {}).await;
    }

    pub async fn command(&mut self, command: &StreamCommand) {
        self.connection
            .send(Frame::control(command).unwrap())
            .await
            .unwrap();
    }

    /// The next `count` bytes Linux sent.
    pub async fn read(&mut self, count: usize) -> Vec<u8> {
        let mut bytes = Vec::new();
        while bytes.len() < count {
            let frame = tokio::time::timeout(WAIT, self.connection.next())
                .await
                .expect("bytes arrive in time")
                .expect("the stream stays open")
                .unwrap();
            match frame {
                Frame::Data(data) => bytes.extend_from_slice(&data),
                other => panic!("expected data, got {other:?}"),
            }
        }
        assert_eq!(bytes.len(), count, "more arrived than was asked for");
        bytes
    }

    /// Everything Linux still sends, and how the stream ends.
    pub async fn finish(&mut self) -> (Vec<u8>, Ending) {
        let mut bytes = Vec::new();
        loop {
            let frame = tokio::time::timeout(WAIT, self.connection.next())
                .await
                .expect("the stream ends in time");
            match frame {
                Some(Ok(Frame::Data(data))) => bytes.extend_from_slice(&data),
                Some(Ok(frame @ Frame::Control(_))) => {
                    let event = frame.decode_control::<StreamEvent>().unwrap().unwrap();
                    assert!(
                        matches!(event, StreamEvent::Exit(_) | StreamEvent::Error(_)),
                        "{event:?}"
                    );
                    let closed = tokio::time::timeout(WAIT, self.connection.next())
                        .await
                        .expect("the daemon closes the stream after its last message");
                    assert!(closed.is_none(), "{closed:?}");
                    return (bytes, Ending::Said(event));
                }
                Some(Ok(other)) => panic!("unexpected frame {other:?}"),
                Some(Err(_)) | None => return (bytes, Ending::Closed),
            }
        }
    }

    /// How the stream ends, expecting nothing more from Linux; the error is the reason the
    /// daemon gave.
    pub async fn failure(&mut self) -> ApiError {
        match self.finish().await {
            (bytes, Ending::Said(StreamEvent::Error(error))) if bytes.is_empty() => error,
            other => panic!("the stream did not fail: {other:?}"),
        }
    }
}
