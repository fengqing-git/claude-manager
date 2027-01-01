//! What a conversation leaves running in the account's Linux when nobody can tell its keeper over
//! the conversation's own host any more: that one ended, or says why the conversation cannot go
//! on. A relay in a host of its own ends it, for as long as that takes; the program keeps its
//! place among the account's until then.

use std::ops::ControlFlow;
use std::sync::Arc;
use std::time::Duration;

use cm_proto::{ChatHostRole, ErrorCode};
use tokio::task::JoinHandle;
use tokio::time::{sleep, timeout};
use tokio_util::sync::CancellationToken;

use super::Around;
use super::link::Link;
use super::program::{self, Wants};
use super::programs::{Slot, Standing};
use super::runner::AgyRunner;
use super::wire::Heard;
use crate::chat_host::{Host, Owned, TapRole};

/// How long that may take: a relay's start, and a program that has to be killed.
pub(super) const LEFT_WAIT: Duration = Duration::from_secs(30);
/// Where it does not end in that time, as while its folder is not shared, it is tried on until its
/// keeper ended it by itself: five minutes after it heard the last of anybody.
const GONE_WAIT: Duration = Duration::from_secs(6 * 60);
/// And how long after one that could not start the next is tried.
const AGAIN_AFTER: Duration = Duration::from_secs(1);

/// A keeper to end.
struct Left {
    /// The chat host it goes by.
    chat: String,
    folder: String,
    /// The program it has; none where that was never heard.
    run: Option<String>,
    slot: Option<Slot>,
}

impl AgyRunner {
    /// Ends the program there may still be, without waiting for that. Nothing once its Linux is
    /// gone, and it with that.
    pub(super) fn end_what_is_left(&mut self) {
        let run = self.link.run().map(|(run, _)| run.to_owned());
        let Some(slot) = self.link.take_left() else {
            return;
        };
        if self.is_account_told || !self.around.accounts.is_up(self.host.instance) {
            return;
        }
        let left = Left {
            chat: self.host.id.clone(),
            folder: self.folder.clone().unwrap_or_default(),
            run,
            slot,
        };
        tracing::info!(host = %self.host.id, "ending what a conversation with Antigravity left running");
        let aside = self.host.aside();
        // Its relays are the daemon's to open, as the conversation's own are.
        if let Err(error) = aside.adopt(self.known_as.clone()) {
            tracing::error!(host = %self.host.id, code = %error.code, "a host made to end a program could not be taken");
        }
        let next = CancellationToken::new();
        let ended = end(Arc::clone(&self.around), aside, left, next.clone());
        self.leaving = Some(Leaving { ended, next });
    }
}

/// What a conversation left running, on its way to its end.
pub(super) struct Leaving {
    ended: JoinHandle<()>,
    next: CancellationToken,
}

impl Leaving {
    /// Resolves once nothing ends the conversation's next program for the one before. That one is
    /// gone, or has had its time: the next ends it as it begins.
    pub(super) async fn over(mut self) {
        if timeout(LEFT_WAIT, &mut self.ended).await.is_err() {
            self.next.cancel();
            let _ = self.ended.await;
        }
    }
}

fn end(
    around: Arc<Around>,
    aside: Arc<Host>,
    left: Left,
    next: CancellationToken,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        // It goes on where one relay ended and the next opens.
        let seat = aside.seat_runner();
        let told = async {
            let mut told = std::pin::pin!(tell(&around, &aside, &left));
            if timeout(LEFT_WAIT, &mut told).await.is_ok() {
                return;
            }
            tracing::warn!(host = %left.chat, "what a conversation with Antigravity left running did not end in time; it is tried on");
            if let Some(slot) = &left.slot {
                slot.stands(Standing::Stuck);
            }
            let _ = timeout(GONE_WAIT, told).await;
        };
        next.run_until_cancelled(told).await;
        aside.remove_aside().await;
        drop((seat, left.slot));
    })
}

/// Until its keeper says that it is over, whatever becomes of a relay before that. Linux takes it
/// along where that stops.
async fn tell(around: &Around, aside: &Arc<Host>, left: &Left) {
    // Nobody asked for Linux to start again.
    while around.accounts.is_up(aside.instance) {
        let role = program::role();
        match around.opener.open(aside, ChatHostRole::Bridge, role).await {
            Ok(relay) => {
                if tell_over(relay, aside, left).await {
                    return;
                }
                tracing::debug!(host = %left.chat, "a relay broke off before it had ended what a conversation with Antigravity left running");
            }
            // It would say the same time and again: the keeper is left to end by itself.
            Err(error) if error.code == ErrorCode::InvalidRequest => {
                tracing::error!(host = %left.chat, words = %error.message, "nothing can end what a conversation with Antigravity left running");
                while around.accounts.is_up(aside.instance) {
                    sleep(AGAIN_AFTER).await;
                }
                continue;
            }
            Err(error) => {
                tracing::debug!(host = %left.chat, code = %error.code, "no way yet to what a conversation with Antigravity left running");
            }
        }
        sleep(AGAIN_AFTER).await;
    }
}

/// Whether the keeper's end was heard over `relay`.
async fn tell_over(relay: Owned, aside: &Arc<Host>, left: &Left) -> bool {
    let mut tap = aside.tap.subscribe();
    let mut link = Link::to_ask(relay);
    let mut is_over = false;
    loop {
        let role = tap.borrow_and_update().bridge;
        if let Some(role) = role.filter(|role| link.is_of(role.generation)) {
            if role.state == TapRole::Running && link.is_new() {
                let run = left.run.as_deref();
                link.greet(program::opening(
                    &left.chat,
                    &left.folder,
                    Wants::End { run },
                ));
            }
            while let ControlFlow::Continue(read) = link.read(aside, role.next).await {
                let is_end =
                    |heard: &Heard| matches!(heard, Heard::Word(word) if word["type"] == "ended");
                is_over |= read.heard.iter().any(is_end);
            }
            if role.state.is_over() {
                return is_over;
            }
        }
        if tap.changed().await.is_err() {
            return is_over;
        }
    }
}
