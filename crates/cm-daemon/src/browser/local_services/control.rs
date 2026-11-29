use std::io;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

use super::policy::lock;
use super::{PolicySnapshot, PreparedCore};
use crate::browser::{control, devtools};

const APPLY_LIMIT: Duration = Duration::from_secs(8);

struct Pending {
    id: u32,
    revision: u32,
    reply: oneshot::Sender<bool>,
}

#[derive(Default)]
pub(crate) struct Control(Mutex<Option<Pending>>);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Acknowledgment {
    v: u8,
    event: String,
    id: u32,
    revision: u32,
    ok: bool,
}

#[derive(Serialize)]
struct Command<'a> {
    v: u8,
    op: &'static str,
    id: u32,
    #[serde(flatten)]
    snapshot: &'a PolicySnapshot,
}

impl Control {
    fn acknowledge(&self, bytes: &[u8]) -> io::Result<()> {
        let ack: Acknowledgment = serde_json::from_slice(bytes).map_err(io::Error::other)?;
        let mut pending = lock(&self.0);
        let expected = pending.as_ref().ok_or_else(invalid)?;
        if ack.v != 1
            || ack.event != "local_policy"
            || ack.id != expected.id
            || ack.revision != expected.revision
        {
            return Err(invalid());
        }
        let expected = pending.take().ok_or_else(invalid)?;
        expected.reply.send(ack.ok).map_err(|_| invalid())?;
        Ok(())
    }

    pub(crate) async fn run<W: AsyncWrite + Unpin>(
        self: Arc<Self>,
        mut core: PreparedCore,
        writer: Arc<tokio::sync::Mutex<W>>,
        stop: CancellationToken,
    ) -> io::Result<()> {
        let _registration = core.registration;
        let mut id = 0_u32;
        let mut revision = core.snapshot.revision;
        loop {
            let update = tokio::select! {
                biased;
                () = stop.cancelled() => return Ok(()),
                update = core.updates.recv() => update.ok_or_else(invalid)?,
            };
            id = id
                .checked_add(1)
                .filter(|id| *id <= i32::MAX as u32)
                .ok_or_else(invalid)?;
            if update.snapshot.revision <= revision {
                stop.cancel();
                let _ = update.applied.send(false);
                return Err(invalid());
            }
            revision = update.snapshot.revision;
            let (reply, answer) = oneshot::channel();
            if lock(&self.0)
                .replace(Pending {
                    id,
                    revision,
                    reply,
                })
                .is_some()
            {
                stop.cancel();
                return Err(invalid());
            }
            let bytes = serde_json::to_vec(&Command {
                v: 1,
                op: "local_policy",
                id,
                snapshot: &update.snapshot,
            })
            .map_err(io::Error::other)?;
            let applying = async {
                control::write(&mut *writer.lock().await, &bytes).await?;
                answer.await.map_err(|_| invalid())
            };
            let applied = tokio::select! {
                biased;
                () = stop.cancelled() => false,
                result = tokio::time::timeout(APPLY_LIMIT, applying) => matches!(result, Ok(Ok(true))),
            };
            lock(&self.0).take();
            let _ = update.applied.send(applied);
            if !applied {
                stop.cancel();
                return Err(invalid());
            }
        }
    }
}

pub(crate) async fn read_frames(
    mut reader: impl AsyncRead + Unpin,
    hub: Option<Arc<devtools::Hub>>,
    local: Option<Arc<Control>>,
) -> io::Result<()> {
    if local.is_none() {
        return devtools::read_frames(reader, hub).await;
    }
    loop {
        let bytes = control::read_bytes(&mut reader).await?;
        let frame: Value = serde_json::from_slice(&bytes).map_err(io::Error::other)?;
        if frame.get("event").and_then(Value::as_str) == Some("local_policy") {
            local.as_ref().ok_or_else(invalid)?.acknowledge(&bytes)?;
        } else {
            hub.as_ref().ok_or_else(invalid)?.handle(&frame)?;
        }
    }
}

fn invalid() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "invalid browser local service acknowledgment",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acknowledges_only_the_pending_exact_generation_once() {
        let control = Control::default();
        let (reply, mut answer) = oneshot::channel();
        *lock(&control.0) = Some(Pending {
            id: 3,
            revision: 7,
            reply,
        });
        let valid = br#"{"v":1,"event":"local_policy","id":3,"revision":7,"ok":true}"#;
        for invalid in [
            br#"{"v":1,"event":"local_policy","id":2,"revision":7,"ok":true}"#.as_slice(),
            br#"{"v":1,"event":"local_policy","id":3,"revision":6,"ok":true}"#,
            br#"{"v":1,"event":"local_policy","id":3,"revision":7,"ok":true,"extra":0}"#,
            br#"{"v":1,"event":"local_policy","id":3,"id":3,"revision":7,"ok":true}"#,
            br#"{"v":1,"event":"local_policy","id":3,"revision":7,"ok":1}"#,
        ] {
            assert!(control.acknowledge(invalid).is_err());
        }
        assert!(control.acknowledge(valid).is_ok());
        assert_eq!(answer.try_recv(), Ok(true));
        assert!(control.acknowledge(valid).is_err());
    }

    #[tokio::test]
    async fn legacy_connection_and_unsolicited_policy_ack_fail_closed() {
        for local in [None, Some(Arc::new(Control::default()))] {
            let (mut writer, reader) = tokio::io::duplex(2048);
            control::write(
                &mut writer,
                br#"{"v":1,"event":"local_policy","id":1,"revision":2,"ok":true}"#,
            )
            .await
            .unwrap();
            assert!(read_frames(reader, None, local).await.is_err());
        }
    }
}
