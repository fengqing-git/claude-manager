//! What Claude Manager and an account's helper say over the helper's socket: one JSON object
//! per line, each at most [`MAX_LINE`] bytes. Who is at the other end comes from the socket
//! (same user, its process id), never from a message.

use cm_model::DesktopApp;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};

use crate::desktop::status::DesktopStatus;

/// A status with an error message is the longest line by far.
pub(super) const MAX_LINE: usize = 64 << 10;

/// From the helper to Claude Manager.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(super) enum FromHelper {
    /// The first line: whose desktop app this helper runs, and which app (Claude Desktop from a
    /// helper that names none, as those before there were two).
    Hello {
        instance: String,
        #[serde(default)]
        app: DesktopApp,
    },
    /// The session's progress; the latest one on connecting, then every change.
    Status { status: DesktopStatus },
    /// A window wants the focus while the person is in Claude Manager, which alone may make
    /// the helper the active app now (macOS's cooperative activation).
    Activate,
}

/// From Claude Manager to the helper.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(super) enum FromMain {
    /// The person opened the account's desktop app again; Claude Manager has just made the
    /// helper the active app.
    Open,
    /// The person closed the account's desktop app from Claude Manager: the session ends as
    /// quitting it from one of its windows does, and the helper with it.
    Close,
    /// The daemon wants the app seen: the windows there are come forward, and none is opened.
    /// Only Google Chrome's helper is sent it.
    Raise,
}

#[derive(Debug, thiserror::Error)]
pub(super) enum ProtocolError {
    #[error("the line is longer than {MAX_LINE} bytes")]
    TooLong,
    #[error("the line is not a known message")]
    Malformed(#[source] serde_json::Error),
    #[error("the socket failed")]
    Io(#[from] std::io::Error),
}

pub(super) async fn write<W, T>(writer: &mut W, message: &T) -> Result<(), ProtocolError>
where
    W: AsyncWrite + Unpin,
    T: Serialize,
{
    let mut line = serde_json::to_vec(message).map_err(ProtocolError::Malformed)?;
    if line.len() >= MAX_LINE {
        return Err(ProtocolError::TooLong);
    }
    line.push(b'\n');
    writer.write_all(&line).await?;
    writer.flush().await?;
    Ok(())
}

/// Reads one message per line; `None` once the other end closed.
pub(super) struct Lines<R> {
    reader: BufReader<R>,
    line: Vec<u8>,
}

impl<R: AsyncRead + Unpin> Lines<R> {
    pub(super) fn new(reader: R) -> Self {
        Self {
            reader: BufReader::new(reader),
            line: Vec::new(),
        }
    }

    pub(super) async fn next<T: DeserializeOwned>(&mut self) -> Result<Option<T>, ProtocolError> {
        self.line.clear();
        loop {
            let buffer = self.reader.fill_buf().await?;
            if buffer.is_empty() {
                return if self.line.is_empty() {
                    Ok(None)
                } else {
                    Err(ProtocolError::Io(std::io::ErrorKind::UnexpectedEof.into()))
                };
            }
            let (taken, has_end) = match buffer.iter().position(|byte| *byte == b'\n') {
                Some(end) => (end + 1, true),
                None => (buffer.len(), false),
            };
            if self.line.len() + taken > MAX_LINE {
                return Err(ProtocolError::TooLong);
            }
            self.line.extend_from_slice(&buffer[..taken]);
            self.reader.consume(taken);
            if has_end {
                self.line.pop();
                return serde_json::from_slice(&self.line)
                    .map(Some)
                    .map_err(ProtocolError::Malformed);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use cm_model::InstanceId;

    use super::*;
    use crate::desktop::status::{AppKey, Phase};

    #[tokio::test]
    async fn carries_messages_one_per_line() {
        let (mut near, far) = tokio::io::duplex(1024);
        let instance = InstanceId::generate();
        let status = DesktopStatus::new(AppKey::claude(instance), Phase::Running);
        write(
            &mut near,
            &FromHelper::Hello {
                instance: instance.to_string(),
                app: DesktopApp::Chrome,
            },
        )
        .await
        .unwrap();
        write(
            &mut near,
            &FromHelper::Status {
                status: status.clone(),
            },
        )
        .await
        .unwrap();
        drop(near);
        let mut lines = Lines::new(far);
        assert_eq!(
            lines.next::<FromHelper>().await.unwrap(),
            Some(FromHelper::Hello {
                instance: instance.to_string(),
                app: DesktopApp::Chrome
            })
        );
        assert_eq!(
            lines.next::<FromHelper>().await.unwrap(),
            Some(FromHelper::Status { status })
        );
        assert_eq!(lines.next::<FromHelper>().await.unwrap(), None);
    }

    #[tokio::test]
    async fn refuses_a_line_that_never_ends_or_means_nothing() {
        let (mut near, far) = tokio::io::duplex(MAX_LINE * 2);
        near.write_all(&vec![b'x'; MAX_LINE + 1]).await.unwrap();
        let mut lines = Lines::new(far);
        assert!(matches!(
            lines.next::<FromMain>().await,
            Err(ProtocolError::TooLong)
        ));

        let (mut near, far) = tokio::io::duplex(1024);
        near.write_all(b"{\"type\":\"quit_everything\"}\n")
            .await
            .unwrap();
        let mut lines = Lines::new(far);
        assert!(matches!(
            lines.next::<FromMain>().await,
            Err(ProtocolError::Malformed(_))
        ));
    }

    #[tokio::test]
    async fn claude_manager_asks_only_to_open_raise_or_close() {
        let (mut near, far) = tokio::io::duplex(1024);
        write(&mut near, &FromMain::Close).await.unwrap();
        write(&mut near, &FromMain::Open).await.unwrap();
        near.write_all(b"{\"type\":\"close\",\"instance\":\"another\"}\n")
            .await
            .unwrap();
        drop(near);
        let mut lines = Lines::new(far);
        assert_eq!(
            lines.next::<FromMain>().await.unwrap(),
            Some(FromMain::Close)
        );
        assert_eq!(
            lines.next::<FromMain>().await.unwrap(),
            Some(FromMain::Open)
        );
        // The helper closes its own account's session only; a name in the line changes nothing.
        assert_eq!(
            lines.next::<FromMain>().await.unwrap(),
            Some(FromMain::Close)
        );
        assert_eq!(lines.next::<FromMain>().await.unwrap(), None);

        for line in [
            &b"{\"type\":\"Close\"}\n"[..],
            b"{\"type\":\"close_all\"}\n",
            b"\"close\"\n",
            b"{\"close\":true}\n",
        ] {
            let (mut near, far) = tokio::io::duplex(1024);
            near.write_all(line).await.unwrap();
            let mut lines = Lines::new(far);
            assert!(
                matches!(
                    lines.next::<FromMain>().await,
                    Err(ProtocolError::Malformed(_))
                ),
                "{}",
                String::from_utf8_lossy(line)
            );
        }
        // Nor is it anything a helper may say.
        let (mut near, far) = tokio::io::duplex(1024);
        near.write_all(b"{\"type\":\"close\"}\n").await.unwrap();
        let mut lines = Lines::new(far);
        assert!(matches!(
            lines.next::<FromHelper>().await,
            Err(ProtocolError::Malformed(_))
        ));
    }

    #[tokio::test]
    async fn a_cut_off_line_is_an_error_not_a_message() {
        let (mut near, far) = tokio::io::duplex(1024);
        near.write_all(b"{\"type\":\"open\"").await.unwrap();
        drop(near);
        let mut lines = Lines::new(far);
        assert!(matches!(
            lines.next::<FromMain>().await,
            Err(ProtocolError::Io(_))
        ));
    }

    #[tokio::test]
    async fn raises_without_opening_and_reads_a_hello_that_names_no_app() {
        let (mut near, far) = tokio::io::duplex(1024);
        write(&mut near, &FromMain::Raise).await.unwrap();
        near.write_all(b"{\"type\":\"hello\",\"instance\":\"x\"}\n")
            .await
            .unwrap();
        drop(near);
        let mut lines = Lines::new(far);
        assert_eq!(
            lines.next::<FromMain>().await.unwrap(),
            Some(FromMain::Raise)
        );
        // A helper from before there were two apps runs Claude Desktop.
        assert_eq!(
            lines.next::<FromHelper>().await.unwrap(),
            Some(FromHelper::Hello {
                instance: "x".into(),
                app: DesktopApp::Claude
            })
        );
    }
}
