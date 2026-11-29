//! `forward_open`, `forward_close` and `forward_list`: a port on `127.0.0.1` and `::1` in the
//! account's Linux whose connections reach a host and port from the server. The hub listens
//! for it like a forwarded MCP server (sharing the account's 64 places); each connection it
//! hands over becomes a `direct-tcpip` channel of a pooled connection. A forward closes with
//! the MCP connection that opened it, when the account loses the server, and when Linux
//! stops.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU16, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError, Weak};

use cm_model::{InstanceId, SshServerId};
use jiff::Timestamp;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use super::arguments::{self, ForwardOpen, ForwardTarget, short};
use super::{Session, authorize};
use crate::mcp::{AccountBridge, ListenFor};
use crate::ssh_servers::activity::{ForwardInfo, Kind};
use crate::ssh_servers::{FORWARD_PREFIX, SshServers, errors};

/// The forwards of every account, by id.
#[derive(Default)]
pub(crate) struct Registry {
    forwards: Mutex<HashMap<String, Arc<Forwarded>>>,
    next: std::sync::atomic::AtomicU64,
}

/// One forwarded port, as the hub reaches it.
pub(crate) struct Forwarded {
    id: String,
    instance: InstanceId,
    /// The MCP connection that opened it.
    owner: u64,
    server: SshServerId,
    server_name: String,
    host: String,
    port: u16,
    local_port: Option<u16>,
    info: Arc<ForwardInfo>,
    ended: CancellationToken,
    servers: Weak<SshServers>,
}

impl std::fmt::Debug for Forwarded {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Forwarded")
            .field("id", &self.id)
            .field("instance", &self.instance)
            .finish_non_exhaustive()
    }
}

/// Counts a forwarded connection while it lasts.
pub(crate) struct Counted(Arc<ForwardInfo>);

impl Drop for Counted {
    fn drop(&mut self) {
        self.0.connections.fetch_sub(1, Ordering::Relaxed);
    }
}

impl Forwarded {
    /// A channel to the target, after checking again that the account may use the server.
    pub(crate) async fn connect(&self) -> Result<cm_ssh::ChannelStream, String> {
        let servers = self.servers.upgrade().ok_or("Claude Manager is stopping")?;
        let authorized = authorize(&servers, self.instance, |server| server.id == self.server)
            .await?
            .ok_or("this account may no longer use that SSH server")?;
        let connection = servers
            .connection(&authorized.record, &authorized.servers)
            .await
            .map_err(|failure| failure.text(&self.server_name))?;
        connection
            .direct_tcpip(&self.host, self.port)
            .await
            .map_err(|error| errors::text(&error, &self.server_name))
    }

    pub(crate) fn counted(&self) -> Counted {
        self.info.connections.fetch_add(1, Ordering::Relaxed);
        Counted(Arc::clone(&self.info))
    }

    /// Cancelled when the forward closes; its connections end with it.
    pub(crate) fn ended(&self) -> &CancellationToken {
        &self.ended
    }
}

impl SshServers {
    /// The forward `id` of `instance`, for a connection the hub accepted on its port.
    pub(crate) async fn forwarded(
        &self,
        instance: InstanceId,
        id: &str,
    ) -> Result<Arc<Forwarded>, String> {
        let forwarded = self
            .forwards
            .forwards
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(id)
            .cloned()
            .filter(|forwarded| forwarded.instance == instance && !forwarded.ended.is_cancelled())
            .ok_or("this forwarded port is closed")?;
        Ok(forwarded)
    }

    /// Has the hub listen for exactly `instance`'s open forwards; their ports in Linux.
    async fn listen_forwards(
        &self,
        bridge: &AccountBridge,
        instance: InstanceId,
    ) -> std::collections::BTreeMap<String, u16> {
        bridge
            .listen_ssh(|| {
                let forwards = self
                    .forwards
                    .forwards
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner);
                let mut wanted: Vec<(&String, &Arc<Forwarded>)> = forwards
                    .iter()
                    .filter(|(_, forwarded)| {
                        forwarded.instance == instance && !forwarded.ended.is_cancelled()
                    })
                    .collect();
                wanted.sort_by_key(|(id, _)| (*id).clone());
                wanted
                    .into_iter()
                    .map(|(id, forwarded)| ListenFor {
                        server: id.clone(),
                        port: forwarded.local_port.unwrap_or(0),
                    })
                    .collect()
            })
            .await
    }

    /// Closes the forwards an MCP connection opened.
    pub(super) async fn close_forwards_of_session(&self, session: &Session) {
        let owned: Vec<Arc<Forwarded>> = self
            .forwards
            .forwards
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .values()
            .filter(|forwarded| forwarded.owner == session.number)
            .cloned()
            .collect();
        for forwarded in owned {
            forwarded.ended.cancel();
        }
    }

    fn forget_forward(&self, id: &str) -> bool {
        self.forwards
            .forwards
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(id)
            .is_some()
    }
}

pub(super) async fn open(
    session: &Session,
    arguments: ForwardOpen,
    server: &mut String,
) -> Result<Value, String> {
    let authorized = session.authorize(&arguments.server).await?;
    authorized.name().clone_into(server);
    if arguments.remote_port == 0 || arguments.local_port == Some(0) {
        return Err("ports are between 1 and 65535".into());
    }
    let host = arguments::remote_host(arguments.remote_host.as_deref())?;
    let permit = session.limits.forward()?;
    let servers = &session.servers;
    let number = servers.forwards.next.fetch_add(1, Ordering::Relaxed) + 1;
    let id = format!("{FORWARD_PREFIX}{number}");
    let target = if host.contains(':') {
        format!("[{host}]:{}", arguments.remote_port)
    } else {
        format!("{host}:{}", arguments.remote_port)
    };
    let info = Arc::new(ForwardInfo {
        id: id.clone(),
        guest_port: AtomicU16::new(0),
        target: target.clone(),
        connections: AtomicU32::new(0),
        opened_at: Timestamp::now(),
    });
    let registered = servers.work.register(
        authorized.record.id,
        Some(session.instance),
        Kind::Forward,
        Some(Arc::clone(&info)),
    );
    let forwarded = Arc::new(Forwarded {
        id: id.clone(),
        instance: session.instance,
        owner: session.number,
        server: authorized.record.id,
        server_name: authorized.record.name.clone(),
        host,
        port: arguments.remote_port,
        local_port: arguments.local_port,
        info: Arc::clone(&info),
        ended: registered.cancelled().clone(),
        servers: Arc::downgrade(servers),
    });
    servers
        .forwards
        .forwards
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(id.clone(), Arc::clone(&forwarded));
    // Closes the port in Linux once the forward ends, however that happens.
    tokio::spawn({
        let (servers, bridge, instance, id) = (
            Arc::clone(servers),
            Arc::clone(&session.bridge),
            session.instance,
            id.clone(),
        );
        async move {
            registered.cancelled().cancelled().await;
            if servers.forget_forward(&id) {
                let _ = servers.listen_forwards(&bridge, instance).await;
            }
            drop((registered, permit));
            tracing::debug!(%instance, forward = %id, "closed a forwarded port");
        }
    });
    let ports = servers
        .listen_forwards(&session.bridge, session.instance)
        .await;
    let port = ports.get(&id).copied().ok_or_else(|| {
            forwarded.ended.cancel();
            "Linux could not open a port for it: its MCP hub is not running, or the account already has 64 forwarded ports with its MCP servers".to_owned()
        })?;
    if let Some(wanted) = arguments.local_port
        && wanted != port
    {
        forwarded.ended.cancel();
        return Err(format!(
            "port {wanted} is taken in Linux; leave local_port out to get a free one"
        ));
    }
    info.guest_port.store(port, Ordering::Relaxed);
    Ok(json!({
        "forward": id,
        "server": forwarded.server_name,
        "local": format!("127.0.0.1:{port}"),
        "port": port,
        "target": target,
        "note": "connect to the local port inside Linux (also on [::1]); it stays open until forward_close or this MCP connection ends",
    }))
}

pub(super) async fn close(
    session: &Session,
    arguments: ForwardTarget,
    server: &mut String,
) -> Result<Value, String> {
    arguments::id(&arguments.forward, "forward")?;
    let forwarded = session
        .servers
        .forwarded(session.instance, &arguments.forward)
        .await
        .map_err(|_| format!("there is no open forward {}", short(&arguments.forward)))?;
    forwarded.server_name.clone_into(server);
    if session.servers.forget_forward(&forwarded.id) {
        let _ = session
            .servers
            .listen_forwards(&session.bridge, session.instance)
            .await;
    }
    forwarded.ended.cancel();
    Ok(json!({"forward": forwarded.id, "state": "closed"}))
}

pub(super) async fn list(session: &Session) -> Result<Value, String> {
    let loaded = session
        .servers
        .load()
        .await
        .map_err(|_| "Claude Manager could not read its SSH servers".to_owned())?;
    let names: HashMap<SshServerId, &str> = loaded
        .servers
        .iter()
        .map(|server| (server.id, server.name.as_str()))
        .collect();
    let forwards: Vec<Value> = session
        .servers
        .work
        .forwards(None, Some(session.instance))
        .into_iter()
        .map(|forward| {
            json!({
                "forward": forward.id,
                "server": names.get(&forward.server).copied().unwrap_or("-"),
                "local": format!("127.0.0.1:{}", forward.guest_port),
                "target": forward.target,
                "connections": forward.connections,
            })
        })
        .collect();
    Ok(json!({"forwards": forwards}))
}
