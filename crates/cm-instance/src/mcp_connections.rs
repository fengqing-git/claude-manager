//! The SSH connections that carry the account's MCP connections into Linux, apart from the one
//! its terminals and the daemon's own programs share (`Machine::connected_client`).
//!
//! Each MCP connection is a program in Linux (`cm-mcp attach`), and hundreds of them run at
//! once. One SSH connection cannot carry that many: `MaxSessions` allows 256, and whatever it
//! says, sshd keeps three files open for each program while its process may open 1,024. More
//! connections, made as they are needed, ask for no new settings in a Linux that is there.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use cm_guest::{GuestClient, GuestError, Session, SessionRequest};
use parking_lot::Mutex;
use tokio::sync::OwnedMutexGuard;
use uuid::Uuid;

use crate::connect;
use crate::error::{InstanceError, Result, chain};
use crate::machine::Machine;

/// Programs one connection carries. Below `MaxSessions` by what may just have ended here and
/// not yet in Linux.
const PROGRAMS: usize = 192;
/// Connections of one account. Together they carry more than the MCP connections it may hold
/// (`MAX_CONNECTIONS` in cm-daemon's `mcp/limits.rs`).
const CONNECTIONS: usize = 3;

/// Of one boot: they go with its [`Machine`].
#[derive(Default)]
pub(crate) struct McpConnections {
    open: Mutex<Vec<Connection>>,
    /// Held while one is made, so programs that start together make no more than they need.
    /// When the last one failed, if it did: whoever waited for it does not try the same again.
    making: Arc<tokio::sync::Mutex<Option<Instant>>>,
}

struct Connection {
    client: GuestClient,
    /// Counts the programs: each one's [`Place`] holds a reference beside this one.
    carried: Arc<()>,
}

/// A program's place on its connection, given back when it drops.
pub(crate) struct Place(Arc<()>);

impl Connection {
    fn programs(&self) -> usize {
        Arc::strong_count(&self.carried) - 1
    }

    fn is_of(&self, place: &Place) -> bool {
        Arc::ptr_eq(&self.carried, &place.0)
    }
}

impl McpConnections {
    /// Starts `argv` in `machine`, from `/`, on a connection that has room for it. One that does
    /// not take it, as when it has just broken, is passed over for another.
    pub(crate) async fn start(
        &self,
        instance: Uuid,
        machine: &Arc<Machine>,
        argv: Vec<String>,
    ) -> Result<(Session, Place)> {
        let mut passed_over: Vec<Place> = Vec::new();
        let mut refusal: Option<GuestError> = None;
        while passed_over.len() <= CONNECTIONS {
            let (client, place) = match self.room(instance, machine, &passed_over).await {
                Ok(found) => found,
                Err(error) => return Err(refusal.map_or(error, InstanceError::from)),
            };
            let request = SessionRequest {
                cwd: PathBuf::from("/"),
                argv: argv.clone(),
                pty: None,
                env: Vec::new(),
            };
            // On a task of its own: once asked for, the program runs in Linux even if the caller
            // stops waiting, and only its session, dropped here then, ends it.
            let starting =
                tokio::spawn(async move { (client.session(request).await, place) }).await;
            let Ok((started, place)) = starting else {
                return Err(GuestError::Closed.into());
            };
            match started {
                Ok(session) => return Ok((session, place)),
                Err(error) => {
                    tracing::debug!(%instance, %error, "an SSH connection did not take an MCP program");
                    refusal = Some(error);
                    passed_over.push(place);
                }
            }
        }
        Err(refusal.unwrap_or(GuestError::Closed).into())
    }

    async fn room(
        &self,
        instance: Uuid,
        machine: &Arc<Machine>,
        passed_over: &[Place],
    ) -> Result<(GuestClient, Place)> {
        if let Some(found) = self.take(passed_over) {
            return Ok(found);
        }
        let asked = Instant::now();
        let failed = Arc::clone(&self.making).lock_owned().await;
        // Others may have made one while this one waited for its turn.
        if let Some(found) = self.take(passed_over) {
            return Ok(found);
        }
        if machine.ended().is_some() {
            return Err(InstanceError::NotRunning);
        }
        if failed.is_some_and(|failed| failed >= asked) {
            return Err(InstanceError::Busy(
                "another SSH connection to its Linux could not be opened",
            ));
        }
        if self.open.lock().len() >= CONNECTIONS {
            return Err(InstanceError::Busy(
                "its SSH connections carry no more MCP connections",
            ));
        }
        // On a task of its own: once begun, it is finished for those in line even if this caller
        // stops waiting. Otherwise each of them in turn would begin one and let go of it, and
        // sshd turns away for a while an address that does so often.
        let making = tokio::spawn(make(instance, Arc::clone(machine), failed));
        making.await.unwrap_or(Err(GuestError::Closed.into()))
    }

    /// A place on the first connection with room, other than those `passed_over`. The ones that
    /// broke go, and so do those with nothing left to carry, unless this program needs them.
    fn take(&self, passed_over: &[Place]) -> Option<(GuestClient, Place)> {
        let mut open = self.open.lock();
        open.retain(|connection| !connection.client.is_closed());
        let found = open
            .iter()
            .find(|connection| {
                connection.programs() < PROGRAMS
                    && !passed_over.iter().any(|place| connection.is_of(place))
            })
            .map(|connection| {
                let place = Place(Arc::clone(&connection.carried));
                (connection.client.clone(), place)
            });
        open.retain(|connection| connection.programs() > 0);
        found
    }
}

/// One more connection, with a place on it for the one who asked. Others that need one wait for as
/// long as this holds `failed`, the lock of [`McpConnections::making`].
async fn make(
    instance: Uuid,
    machine: Arc<Machine>,
    mut failed: OwnedMutexGuard<Option<Instant>>,
) -> Result<(GuestClient, Place)> {
    let made = connect::connect_once(machine.guest(), machine.auth()).await;
    let client = made.inspect_err(|error| {
        // Once, however many wait for it and ask again: those hear that it failed, not why.
        if failed.is_none() {
            tracing::warn!(%instance, error = %chain(error), "could not open another SSH connection for MCP");
        }
        *failed = Some(Instant::now());
    })?;
    *failed = None;
    let carried = Arc::new(());
    let place = Place(Arc::clone(&carried));
    let mut open = machine.mcp.open.lock();
    open.push(Connection {
        client: client.clone(),
        carried,
    });
    tracing::debug!(%instance, open = open.len(), "opened an SSH connection for MCP");
    Ok((client, place))
}
