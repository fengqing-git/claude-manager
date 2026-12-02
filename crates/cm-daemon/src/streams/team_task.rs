//! `team.taskTools`: the `task` MCP server for an agent working on a crew's task on this computer.
//! The agent's Claude Code runs `cm team-task <job> <token>`, whose standard input and output
//! are this stream's bytes; only the run's own token opens it, and it ends with the run.

use std::sync::Arc;

use bytes::Bytes;
use cm_platform::ipc::Stream as IpcStream;
use cm_proto::{
    ApiError, Frame, FrameCodec, Response, StreamCommand, TeamTaskTools, TeamTaskToolsOpened,
};
use futures::{SinkExt, StreamExt};
use tokio::sync::mpsc;
use tokio_util::codec::Framed;
use tokio_util::sync::CancellationToken;

use super::send;
use crate::daemon::Daemon;
use crate::errors::api;
use crate::mcp::{GuestPipe, ToGuest};

/// Chunks queued each way.
const DEPTH: usize = 16;

pub(super) async fn serve(
    daemon: Arc<Daemon>,
    framed: Framed<IpcStream, FrameCodec>,
    id: u32,
    params: TeamTaskTools,
) {
    let (mut sink, mut frames) = framed.split();
    let admitted = if daemon.crew.has_task(&params.job) {
        daemon.crew.admits_task_token(&params.job, &params.token)
    } else {
        Err("this task is over, so its tools are closed".to_owned())
    };
    if let Err(reason) = admitted {
        let error = ApiError::invalid_request(reason).with_param("job", &params.job);
        let _ = send(&mut sink, &Response::new(id, Err(error))).await;
        return;
    }
    let accepted = serde_json::to_value(TeamTaskToolsOpened {}).map_err(api);
    if send(&mut sink, &Response::new(id, accepted)).await.is_err() {
        return;
    }
    let (to_tools, from_client) = mpsc::channel::<Bytes>(DEPTH);
    let (to_client, mut from_tools) = mpsc::channel::<ToGuest>(DEPTH);
    let pipe = GuestPipe {
        input: to_client,
        output: from_client,
    };
    let cancel = CancellationToken::new();
    let (job, token) = (params.job.clone(), params.token.clone());
    let serving = tokio::spawn(crate::crew::serve_task(
        Arc::clone(&daemon.crew),
        job,
        token,
        None,
        pipe,
        cancel.clone(),
    ));
    tracing::debug!(job = %params.job, "an agent's task tools opened");
    let inbound = async {
        while let Some(frame) = frames.next().await {
            match frame {
                Ok(Frame::Data(bytes)) => {
                    if to_tools.send(bytes).await.is_err() {
                        return;
                    }
                }
                Ok(Frame::Control(json)) => {
                    if matches!(
                        serde_json::from_slice::<StreamCommand>(&json),
                        Ok(StreamCommand::Eof {} | StreamCommand::Close {})
                    ) {
                        return;
                    }
                }
                Ok(Frame::Stderr(_)) | Err(_) => return,
            }
        }
    };
    let outbound = async {
        while let Some(message) = from_tools.recv().await {
            match message {
                ToGuest::Data(bytes) => {
                    if sink.send(Frame::Data(bytes)).await.is_err() {
                        return;
                    }
                }
                ToGuest::Eof => return,
            }
        }
    };
    tokio::select! {
        () = inbound => {}
        () = outbound => {}
        () = daemon.closing.cancelled() => {}
    }
    cancel.cancel();
    let _ = serving.await;
    tracing::debug!(job = %params.job, "an agent's task tools closed");
}
