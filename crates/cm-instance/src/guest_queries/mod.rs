//! One long-lived helper per running Linux that answers the daemon's frequent questions —
//! which conversations are open, and the transcripts on Linux's own disk — so asking does not
//! start Python each time (`docs/instance.md` 〈閒置時的 CPU〉).
//!
//! The first question after Linux is ready starts it as a service session over the machine's
//! SSH connection: no terminal, never counted as activity, and gone with the connection or the
//! VM. It runs the same `conversation.py open` and `list.py` code as the one-shot commands, a
//! thread per request, and answers with the output those commands would give, bounded the same
//! way. Whenever it cannot answer — it could not start, it exited, a reply was late, malformed
//! or too long — it is dropped, that one question is asked with the one-shot command as before,
//! and the next question starts a new helper.

mod connection;
mod frame;

use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use cm_guest::{GuestClient, Output, SessionInput, SessionRequest, Signal};
use tokio::sync::mpsc;
use tokio::time::Instant;

use crate::machine::Machine;
use connection::{Connection, End, Failure, Health, Life};

pub(crate) use frame::Query;

/// Never names the program it serves: `conversation.py` takes a process whose command line
/// does that for a live conversation (`is_claude`), and this one stays up.
const HELPER: &str = include_str!("helper.py");
/// The session launcher puts `~/.local/bin` first in `PATH`; without it, `python3` is the one
/// the one-shot commands run, whatever a person keeps there.
const LAUNCH: &str = r#"PATH=${PATH#"$HOME/.local/bin:"}; exec python3 -I -c "$1""#;
/// For sending the KILL and closing the channel of a helper that ended.
const END_TIMEOUT: Duration = Duration::from_secs(5);
/// How long the helper may take before its question goes to the one-shot command: far more than
/// it needs (the open check takes microseconds, a listing stops reading at 8 s), and short
/// enough that after a helper that hangs the one-shot command still fits in the caller's own
/// limit (5 s for the open check when a conversation is deleted, 20 s for a listing).
const OPEN_WAIT: Duration = Duration::from_secs(2);
const LIST_WAIT: Duration = Duration::from_secs(10);

/// The helper of one machine (one boot); dropped with it.
pub(crate) struct QueryHelper {
    current: tokio::sync::Mutex<Option<Arc<Connection>>>,
    health: Arc<Health>,
}

impl QueryHelper {
    pub(crate) fn new() -> Self {
        Self {
            current: tokio::sync::Mutex::new(None),
            health: Arc::default(),
        }
    }
}

/// The helper's answer to `query`, cut at `max_output` and given at most `timeout` as the
/// one-shot command is (they are taken apart from its `RunOpts`, which cannot be shared across
/// threads); `None` when the caller should run the one-shot command instead.
pub(crate) async fn ask(
    machine: &Machine,
    client: &GuestClient,
    query: Query,
    input: &[u8],
    (timeout, max_output): (Duration, usize),
) -> Option<Output> {
    let wait = match query {
        Query::Open => OPEN_WAIT,
        Query::List => LIST_WAIT,
    };
    let deadline = Instant::now() + timeout.min(wait);
    let started = tokio::time::timeout_at(deadline, connection(machine, client)).await;
    let connection = started.ok().flatten()?;
    let asked = connection.ask(query, input, max_output, deadline);
    match tokio::time::timeout_at(deadline, asked).await {
        Ok(Ok(output)) => Some(output),
        Ok(Err(Failure::Busy)) => {
            tracing::debug!(?query, "the conversation query helper is busy");
            None
        }
        Ok(Err(Failure::Ended)) => None,
        Err(_) => {
            connection.fail(&End::Overdue);
            None
        }
    }
}

/// The running helper, started if there is none.
async fn connection(machine: &Machine, client: &GuestClient) -> Option<Arc<Connection>> {
    let helper = &machine.queries;
    let mut current = helper.current.lock().await;
    if let Some(connection) = current.as_ref().filter(|connection| !connection.is_ended()) {
        return Some(Arc::clone(connection));
    }
    *current = None;
    // Going away: a new helper would end at once. Just failed: this question goes one-shot.
    if machine.tasks.is_cancelled() || helper.health.is_resting() {
        return None;
    }
    let request = SessionRequest {
        cwd: machine.user.home.clone().into(),
        argv: argv(),
        pty: None,
        env: Vec::new(),
    };
    let session = match client.session(request).await {
        Ok(session) => session,
        Err(error) => {
            helper.health.failed(&format_args!("cannot start: {error}"));
            return None;
        }
    };
    let life = Life::new(machine.tasks.child_token(), Arc::clone(&helper.health));
    let (connection, frames) = Connection::new(session.events, life.clone());
    tokio::spawn(write(session.input, frames, life));
    connection.send_sources(frame::sources(
        crate::conversation_files::SCRIPT,
        crate::conversation_list::SCRIPT,
    ));
    let connection = Arc::new(connection);
    *current = Some(Arc::clone(&connection));
    Some(connection)
}

fn argv() -> Vec<String> {
    ["sh", "-c", LAUNCH, "sh", HELPER]
        .into_iter()
        .map(str::to_owned)
        .collect()
}

/// Whether a session runs the query helper (for the fake guest).
#[cfg(feature = "test-util")]
pub(crate) fn is_helper(argv: &[String]) -> bool {
    *argv == self::argv()
}

/// Writes the frames in order until the helper ends, then makes sure it is gone in Linux too:
/// one that hangs gets a KILL, one that is fine also ends at the closed channel.
async fn write(input: SessionInput, mut frames: mpsc::Receiver<Bytes>, life: Life) {
    loop {
        let frame = tokio::select! {
            () = life.ended() => break,
            frame = frames.recv() => frame,
        };
        let Some(frame) = frame else {
            break;
        };
        let written = tokio::select! {
            () = life.ended() => break,
            written = input.write(frame) => written,
        };
        if let Err(error) = written {
            tracing::debug!(%error, "cannot write to the conversation query helper");
            life.fail(&End::Unwritable);
            break;
        }
    }
    let end = async {
        let _ = input.signal(Signal::KILL).await;
        let _ = input.close().await;
    };
    let _ = tokio::time::timeout(END_TIMEOUT, end).await;
}

#[cfg(test)]
mod connection_tests;
#[cfg(test)]
#[cfg(unix)]
mod tests;
