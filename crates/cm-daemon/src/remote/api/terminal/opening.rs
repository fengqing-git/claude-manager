//! One opening of a conversation's terminal by a phone's session, as the session, its follower
//! and the work that types into it share it: what waits to be sent, the phone's place beside the
//! terminal's window, and what the audit log is owed of its keys.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use cm_chat_proto::ChatRef;
use cm_proto::RemoteOutcome;
use cm_remote::api::TerminalEndReason;
use tokio::sync::Notify;
use tokio::time::Instant;

use super::backlog::Backlog;
use crate::chat_host::{Host, PhoneSeat};
use crate::remote::api::gate::Action;
use crate::remote::audit;
use crate::remote::secrets::PhoneId;
use crate::remote::store::Keep;

/// The keys of an opening go to the audit log as one count this often.
const KEYS_EVERY: Duration = Duration::from_secs(60);

pub(crate) struct Opening {
    pub(crate) terminal: String,
    /// As the phone named it.
    pub(crate) chat: ChatRef,
    backlog: Mutex<Backlog>,
    /// The session wants a fresh screen from the follower.
    pub(crate) resync: Notify,
    /// The opening was ended from outside its follower: the follower stops.
    pub(crate) stop: Notify,
    pub(crate) seat: PhoneSeat,
    phone: PhoneId,
    keep: Keep,
    /// Keys pressed since the last entry, and since when.
    keys: Mutex<(u64, Instant)>,
}

impl Opening {
    pub(crate) fn new(
        terminal: String,
        chat: ChatRef,
        backlog: Backlog,
        seat: PhoneSeat,
        (phone, keep): (PhoneId, Keep),
    ) -> Self {
        Self {
            terminal,
            chat,
            backlog: Mutex::new(backlog),
            resync: Notify::new(),
            stop: Notify::new(),
            seat,
            phone,
            keep,
            keys: Mutex::new((0, Instant::now())),
        }
    }

    pub(crate) fn backlog(&self) -> MutexGuard<'_, Backlog> {
        // Plain values; whole after any panic.
        self.backlog.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn backlog_lock(&self) -> &Mutex<Backlog> {
        &self.backlog
    }

    pub(crate) fn host(&self) -> &Arc<Host> {
        self.seat.host()
    }

    /// Nothing that waited goes; the follower sends a fresh screen first.
    pub(crate) fn resync(&self) {
        self.backlog().resync();
        self.resync.notify_one();
    }

    /// The person at the computer sent the phone away from the terminal.
    pub(crate) fn end_on_computer(&self) {
        self.backlog().end(TerminalEndReason::ClosedOnComputer);
        self.stop.notify_one();
    }

    /// One of this opening's actions for the audit log: codes and a count, never what was typed.
    pub(crate) async fn record(&self, action: Action, outcome: RemoteOutcome, amount: Option<u64>) {
        let mut record = audit::action(
            action.code(),
            self.phone,
            Some(self.chat.instance),
            Some(self.chat.session.clone()),
            outcome,
        );
        record.amount = amount;
        self.keep.audit(record).await;
    }

    /// `count` more keys pressed: they go to the log once a minute has passed since the last.
    pub(crate) async fn pressed(&self, count: usize) {
        let due = {
            let mut keys = self.keys.lock().unwrap_or_else(PoisonError::into_inner);
            keys.0 += count as u64;
            if keys.1.elapsed() >= KEYS_EVERY {
                let due = keys.0;
                *keys = (0, Instant::now());
                Some(due)
            } else {
                None
            }
        };
        if let Some(count) = due {
            self.record(Action::TerminalKeys, RemoteOutcome::Succeeded, Some(count))
                .await;
        }
    }
}

impl Drop for Opening {
    /// The keys not yet in the log go there now, and that it closed.
    fn drop(&mut self) {
        let count = self.keys.get_mut().map_or(0, |keys| keys.0);
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let entry = |action: Action, amount: Option<u64>| {
            let mut record = audit::action(
                action.code(),
                self.phone,
                Some(self.chat.instance),
                Some(self.chat.session.clone()),
                RemoteOutcome::Succeeded,
            );
            record.amount = amount;
            record
        };
        let mut records = Vec::with_capacity(2);
        if count > 0 {
            records.push(entry(Action::TerminalKeys, Some(count)));
        }
        records.push(entry(Action::TerminalClose, None));
        let keep = self.keep.clone();
        runtime.spawn(async move {
            for record in records {
                keep.audit(record).await;
            }
        });
    }
}
