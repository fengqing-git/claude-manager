use std::future::pending;
use std::io;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use cm_model::{Folder, InstanceId};
use serde_json::Value;
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::console_reset::ConsoleReset;
use super::protocol::{self, Requests};
use super::{Service, sharing};
use super::{blocked, local_tools_pending};
use crate::browser::devtools::Connection;
use crate::errors::Chain;
use crate::mcp::pipe::{GuestPipe, ToGuest};

/// How long the first browser call may wait for the account browser to open.
const BROWSER_LIMIT: Duration = Duration::from_secs(120);

pub(in crate::mcp) struct Access {
    service: Arc<Service>,
    instance: InstanceId,
    roots: Arc<[Folder]>,
    #[cfg(test)]
    local_context: Option<super::local_tools::Context>,
    #[cfg(test)]
    browser: Option<Arc<crate::browser::devtools::Hub>>,
}

impl Access {
    pub(in crate::mcp) fn new(
        service: Arc<Service>,
        instance: InstanceId,
        roots: Vec<Folder>,
    ) -> Self {
        Self {
            service,
            instance,
            roots: roots.into(),
            #[cfg(test)]
            local_context: None,
            #[cfg(test)]
            browser: None,
        }
    }

    /// Fixtures without a daemon connect again through this browser's hub.
    #[cfg(test)]
    pub(super) fn with_browser(mut self, hub: Arc<crate::browser::devtools::Hub>) -> Self {
        self.browser = Some(hub);
        self
    }

    async fn browser(&self) -> io::Result<Connection> {
        #[cfg(test)]
        if let Some(hub) = &self.browser {
            return hub.connect().await;
        }
        self.service.browser(self.instance).await
    }

    #[cfg(test)]
    pub(super) fn with_local_context(mut self, context: super::local_tools::Context) -> Self {
        self.local_context = Some(context);
        self
    }

    fn local_context(&self) -> Option<super::local_tools::Context> {
        #[cfg(test)]
        if let Some(context) = &self.local_context {
            return Some(context.clone());
        }
        self.service.local_context(self.instance)
    }
}

pub(in crate::mcp) async fn serve<R, W>(
    access: Access,
    pipe: GuestPipe,
    reader: R,
    writer: W,
    cancel: &CancellationToken,
) -> io::Result<()>
where
    R: AsyncRead + Unpin + Send + 'static,
    W: AsyncWrite + Unpin,
{
    carry(access, pipe, reader, writer, cancel, None).await
}

pub(super) async fn carry<R, W>(
    access: Access,
    pipe: GuestPipe,
    reader: R,
    writer: W,
    cancel: &CancellationToken,
    mut cdp: Option<Connection>,
) -> io::Result<()>
where
    R: AsyncRead + Unpin + Send + 'static,
    W: AsyncWrite + Unpin,
{
    let GuestPipe { input, mut output } = pipe;
    let reading = cancel.child_token();
    let _reading = reading.clone().drop_guard();
    let (messages, mut replies) = tokio::sync::mpsc::channel(1);
    tokio::spawn(async move {
        let mut reader = BufReader::new(reader);
        loop {
            let message = tokio::select! {
                () = reading.cancelled() => return,
                message = protocol::read(&mut reader) => message,
            };
            let is_final = !matches!(&message, Ok(Some(_)));
            let sent = tokio::select! {
                () = reading.cancelled() => return,
                outcome = messages.send(message) => outcome,
            };
            if sent.is_err() || is_final {
                return;
            }
        }
    });
    let mut requests = Requests::default();
    let mut roots_requests = protocol::RootsRequests::default();
    let local_stop = cancel.child_token();
    let _local_stop = local_stop.clone().drop_guard();
    let mut local_requests = local_tools_pending::Pending::default();
    let mut writer = Some(writer);
    let mut ended = None;
    // Node was told its browser connection closed and has not confirmed yet: CDP it sends
    // until then belongs to the closed connection.
    let mut closing = false;
    let mut resets = ConsoleReset::default();
    loop {
        let clearing = resets.deadline();
        let cleared = async {
            match clearing {
                Some(deadline) => tokio::time::sleep_until(deadline).await,
                None => pending().await,
            }
        };
        let response = async {
            match cdp.as_mut() {
                Some(connection) => connection.output.recv().await,
                None => pending().await,
            }
        };
        let ending = async {
            match ended {
                Some(deadline) => tokio::time::sleep_until(deadline).await,
                None => pending().await,
            }
        };
        tokio::select! {
            biased;
            ()=cancel.cancelled()=>return Ok(()),
            ()=input.closed()=>return Ok(()),
            ()=ending=>return Err(io::ErrorKind::TimedOut.into()),
            response=local_requests.next(),if !local_requests.is_empty()=>{
                let response=response?;
                if ended.is_none() {
                    write(node_input(&mut writer)?, &protocol::wrap("local_services",response)?, cancel).await?;
                }
            }
            ()=cleared=>{
                let late=resets.expired(Instant::now());
                if let Some(connection)=&cdp && ended.is_none() {
                    for messages in late {
                        tracing::warn!(instance=%access.instance, "the account browser did not clear a page's console history in time; enabling Runtime anyway");
                        match pass(connection, &messages, cancel).await {
                            Passed::Sent=>{}
                            Passed::Cancelled=>return Ok(()),
                            Passed::Failed(error)=>{
                                tracing::warn!(instance=%access.instance, error=%Chain(&error), "could not pass a managed DevTools call to the account browser; the next browser tool call reconnects");
                                cdp=None;
                                resets.clear();
                                closing=tell_closed(&mut writer, cancel).await?;
                                break;
                            }
                        }
                    }
                }
            }
            packet=response=>{
                match packet {
                    Some(packet) => if let Some(released)=resets.answer(&packet.message, Instant::now()) {
                        if let Some(error)=&released.error {
                            tracing::warn!(instance=%access.instance, %error, "the account browser could not clear a page's console history; enabling Runtime anyway");
                        }
                        if let Some(connection)=&cdp && ended.is_none() {
                            match pass(connection, &released.messages, cancel).await {
                                Passed::Sent=>{}
                                Passed::Cancelled=>return Ok(()),
                                Passed::Failed(error)=>{
                                    tracing::warn!(instance=%access.instance, error=%Chain(&error), "could not pass a managed DevTools call to the account browser; the next browser tool call reconnects");
                                    cdp=None;
                                    resets.clear();
                                    closing=tell_closed(&mut writer, cancel).await?;
                                }
                            }
                        }
                    } else if ended.is_none() {
                        write(node_input(&mut writer)?, &protocol::wrap("cdp",packet.message.clone())?, cancel).await?;
                    },
                    None => {
                        resets.clear();
                        let ending=cdp.take().and_then(|connection| connection.ending());
                        tracing::warn!(instance=%access.instance, reason=%ending.map_or_else(|| "it stopped without a reason".to_owned(), |ending| ending.to_string()), "the account browser ended a managed DevTools connection; the next browser tool call reconnects");
                        if ended.is_none() {
                            closing=tell_closed(&mut writer, cancel).await?;
                        }
                    }
                }
            }
            message=replies.recv()=>{
                let Some(message)=message.transpose()?.flatten() else {let _=send(&input, ToGuest::Eof, cancel).await;return Ok(());};
                let (channel,message)=protocol::unwrap(message)?;
                if channel=="local_services" {
                    if ended.is_some() {return Err(protocol::invalid());}
                    local_requests.start(&message,access.local_context(),local_stop.clone())?;
                } else if channel=="roots" {
                    let id=roots_requests.accept(message)?;
                    let valid=sharing::unchanged(Arc::clone(&access.roots), cancel).await?;
                    write(node_input(&mut writer)?, &protocol::wrap("roots",serde_json::json!({"id":id,"valid":valid}))?, cancel).await?;
                    if !valid {
                        return Err(io::Error::new(io::ErrorKind::PermissionDenied,"managed browser shared roots changed"));
                    }
                } else if channel=="mcp" {
                    let mut message=message;
                    blocked::hide_tools(&mut message);
                    let mut bytes=serde_json::to_vec(&message)?;
                    if bytes.len()>protocol::MCP_LIMIT {return Err(protocol::invalid());}
                    bytes.push(b'\n');
                    send(&input, ToGuest::Data(Bytes::from(bytes)), cancel).await?;
                } else if channel=="closed" {
                    if !closing || message.as_object().is_none_or(|fields| !fields.is_empty()) {
                        return Err(protocol::invalid());
                    }
                    closing=false;
                } else if closing || ended.is_some() {
                    // Meant for the closed browser connection, or Claude Code already left.
                } else if let Some(refusal)=blocked::cdp_refusal(&message) {
                    write(node_input(&mut writer)?, &protocol::wrap("cdp",refusal)?, cancel).await?;
                } else {
                    if cdp.is_none() {
                        let opened=tokio::select! {
                            ()=cancel.cancelled()=>return Ok(()),
                            result=tokio::time::timeout(BROWSER_LIMIT,access.browser())=>result.map_err(|_| io::Error::new(io::ErrorKind::TimedOut,"the account browser did not open in time")).and_then(|opened| opened),
                        };
                        match opened {
                            Ok(connection)=>cdp=Some(connection),
                            Err(error)=>{
                                tracing::warn!(instance=%access.instance, error=%Chain(&error), "could not reach the account browser for a managed DevTools call; the next browser tool call tries again");
                                closing=tell_closed(&mut writer, cancel).await?;
                                continue;
                            }
                        }
                    }
                    if let Some(connection)=&cdp {
                        let messages=resets.outgoing(message, Instant::now());
                        match pass(connection, &messages, cancel).await {
                            Passed::Sent=>{}
                            Passed::Cancelled=>return Ok(()),
                            Passed::Failed(error)=>{
                                tracing::warn!(instance=%access.instance, error=%Chain(&error), "could not pass a managed DevTools call to the account browser; the next browser tool call reconnects");
                                cdp=None;
                                resets.clear();
                                closing=tell_closed(&mut writer, cancel).await?;
                            }
                        }
                    }
                }
            }
            chunk=output.recv(),if ended.is_none()=>{
                match chunk {
                    Some(chunk)=>{
                        for message in requests.push(&chunk)? {
                            if blocked::is_blocked_call(&message) {
                                if let Some(refusal)=blocked::tool_refusal(&message) {
                                    let mut bytes=serde_json::to_vec(&refusal)?;
                                    bytes.push(b'\n');
                                    send(&input, ToGuest::Data(Bytes::from(bytes)), cancel).await?;
                                }
                            } else {
                                write(node_input(&mut writer)?, &protocol::wrap("mcp",message)?, cancel).await?;
                            }
                        }
                    }
                    None=>{
                        local_stop.cancel();
                        if let Some(mut writer) = writer.take() {
                            tokio::time::timeout(Duration::from_secs(10), writer.shutdown()).await.map_err(io::Error::other)??;
                            drop(writer);
                        }
                        ended=Some(Instant::now()+Duration::from_secs(30));
                    }
                }
            }
        }
    }
}

enum Passed {
    Sent,
    Cancelled,
    Failed(io::Error),
}

/// Sends to the browser in order, stopping at the first message it cannot take.
async fn pass(connection: &Connection, messages: &[Value], cancel: &CancellationToken) -> Passed {
    for message in messages {
        tokio::select! {
            () = cancel.cancelled() => return Passed::Cancelled,
            outcome = connection.send(message) => {
                if let Err(error) = outcome {
                    return Passed::Failed(error);
                }
            }
        }
    }
    Passed::Sent
}

/// Tells Node its browser connection is gone, so only the call in flight fails and the next
/// one connects again. Returns that Node's confirmation is now awaited.
async fn tell_closed<W: AsyncWrite + Unpin>(
    writer: &mut Option<W>,
    cancel: &CancellationToken,
) -> io::Result<bool> {
    let frame = protocol::wrap("closed", serde_json::json!({}))?;
    write(node_input(writer)?, &frame, cancel).await?;
    Ok(true)
}

fn node_input<W>(writer: &mut Option<W>) -> io::Result<&mut W> {
    writer.as_mut().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::BrokenPipe,
            "the managed browser server's input was already closed",
        )
    })
}

async fn send(
    input: &tokio::sync::mpsc::Sender<ToGuest>,
    message: ToGuest,
    cancel: &CancellationToken,
) -> io::Result<()> {
    tokio::select! {
        () = cancel.cancelled() => Err(io::ErrorKind::Interrupted.into()),
        outcome = tokio::time::timeout(Duration::from_secs(10), input.send(message)) => {
            outcome.map_err(io::Error::other)?.map_err(|_| io::Error::new(
                io::ErrorKind::BrokenPipe,
                "Claude Code's side of the connection closed",
            ))
        }
    }
}

async fn write(
    writer: &mut (impl AsyncWrite + Unpin),
    bytes: &[u8],
    cancel: &CancellationToken,
) -> io::Result<()> {
    tokio::select! {
        () = cancel.cancelled() => Err(io::ErrorKind::Interrupted.into()),
        outcome = tokio::time::timeout(Duration::from_secs(10), writer.write_all(bytes)) => {
            outcome.map_err(io::Error::other)?
        }
    }
}

#[cfg(test)]
#[path = "proxy_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "proxy_burst_tests.rs"]
mod burst_tests;
