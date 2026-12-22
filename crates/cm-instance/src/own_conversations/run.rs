//! When the account's own conversations are brought over: before the view leads to the library's
//! project folders instead of the account's own, so that what is in use goes on where it was, and
//! once nothing in Linux writes to the account's own any more.

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use tokio::time::Instant;

use super::merge::{Counts, Merge, Settled, Writers};
use super::survey::{Known, Project, Survey, has_changed, survey};
use super::{Clock, Places};
use crate::conversation_move;
use crate::conversation_status::{self, ConversationLayout, ConversationMount, ConversationMove};
use crate::error::chain;
use crate::machine::Machine;
use crate::open_conversations;
use crate::runtime::Inner;
use crate::shares::SharePlan;

/// What the start of Linux waits for it, and a change of the shared folders; the rest is done
/// beside the view.
const BOOT_LIMIT: Duration = Duration::from_secs(15);
const LIVE_LIMIT: Duration = Duration::from_secs(5);
const LIMIT: Duration = Duration::from_secs(600);
/// What the calls may take that go on once the time is over.
const GRACE: Duration = Duration::from_secs(5);
const SURVEY_LIMIT: Duration = Duration::from_secs(5);
/// Linux remembers for a second where a name led.
const FORGOTTEN_AFTER: Duration = Duration::from_secs(2);
/// How often it is looked into again when the view changed meanwhile.
const ROUNDS: u32 = 3;
/// How long Linux is asked which conversations are open, as it may still be starting, and the
/// pause before it is asked again.
const ASKING_LIMIT: Duration = Duration::from_secs(60);
const ASKING_PAUSE: Duration = Duration::from_secs(2);
/// How often the project folders on both sides are compared while the view stays as it is.
const RECHECK: Duration = Duration::from_secs(60);

/// Copies what `plan` makes the library's before the view leads there. Before Linux has the view
/// for the first time everything is brought over; while it has it, a move into it begins, which
/// [`after_switch`] ends.
pub(crate) async fn before_switch(inner: &Arc<Inner>, machine: &Arc<Machine>, plan: &SharePlan) {
    let Some(layout) = conversation_status::layout(plan) else {
        return;
    };
    let is_first = machine.conversations() == ConversationMount::Pending;
    // A project folder the library has none of covers nothing while the view stays as it is.
    let is_switching = shown(machine).as_ref() != Some(&layout);
    let projects = match look(&layout, is_switching, SURVEY_LIMIT).await {
        Some(found) if found.is_empty() => return,
        Some(found) => found.projects,
        // What there may be is found once the view leads there.
        None if is_switching && !is_first => Vec::new(),
        None => return,
    };
    let places = places(inner, layout);
    if is_first {
        let run = Run::new(places, HashSet::new(), Writers::None, BOOT_LIMIT);
        let settled = run.copy(projects).await;
        run.put_away(settled).await;
        run.log(inner);
        return;
    }
    conversation_move::begin(inner, machine);
    if is_switching {
        // Without an answer nothing is copied first, and nothing else differs.
        let in_use = in_use(inner).await.unwrap_or_default();
        let run = Run::new(places, in_use, Writers::All, LIVE_LIMIT);
        run.copy(projects).await;
    }
}

/// Brings over what is left once the view leads to the library's, `switched` at the latest, and
/// puts the account's own project folders away. Whether every conversation is in the view now.
pub(crate) async fn after_switch(
    inner: &Arc<Inner>,
    machine: &Arc<Machine>,
    switched: Instant,
) -> ConversationMove {
    for _ in 0..ROUNDS {
        let ConversationMount::Mounted(layout) = machine.conversations() else {
            return ConversationMove::Done;
        };
        let Some(found) = look(&layout, false, LIMIT).await else {
            return ConversationMove::Unfinished;
        };
        if found.is_empty() {
            return ConversationMove::Done;
        }
        if shown(machine).as_ref() != Some(&layout) {
            return ConversationMove::Unfinished;
        }
        tokio::time::sleep_until(switched + FORGOTTEN_AFTER).await;
        // Of a conversation that goes on in Linux, the library's lines are the later ones.
        let Some(in_use) = in_use_by_now(inner).await else {
            return ConversationMove::Unfinished;
        };
        let run = Run::new(places(inner, layout.clone()), in_use, Writers::Shown, LIMIT);
        let settled = run.copy(found.projects).await;
        // The view must not change while a folder it shows is taken away.
        let shares = inner.shares_lock.lock().await;
        if shown(machine) != Some(layout) {
            drop(shares);
            continue;
        }
        run.put_away(settled).await;
        drop(shares);
        run.log(inner);
        return match found.unread {
            0 => run.counts().outcome(),
            _ => ConversationMove::Unfinished,
        };
    }
    ConversationMove::Unfinished
}

/// The library may get a project folder while the view shows the account's own of that name: a
/// conversation is started in the project on this computer, say. That covers the account's own
/// just as a shared folder that comes back does.
pub(crate) async fn watch(inner: &Arc<Inner>, machine: &Arc<Machine>) {
    let mut known = Known::default();
    let mut retries = Retries::default();
    // Nothing is left, but the last move did not say so.
    let mut is_said_again = false;
    loop {
        tokio::time::sleep(RECHECK).await;
        let progress = machine.conversation_move();
        let ConversationMount::Mounted(layout) = machine.conversations() else {
            continue;
        };
        if progress == Some(ConversationMove::Moving) {
            continue;
        }
        let sides = layout.clone();
        let looking = tokio::task::spawn_blocking(move || {
            let is_new = has_changed(&sides, &mut known);
            (known, is_new)
        });
        let Ok((kept, is_new)) = looking.await else {
            return;
        };
        known = kept;
        let is_unfinished = progress == Some(ConversationMove::Unfinished);
        if is_new || !is_unfinished {
            retries = Retries::default();
            is_said_again = false;
        }
        if !is_new && !(is_unfinished && retries.is_due()) {
            continue;
        }
        let Some(found) = look(&layout, false, LIMIT).await else {
            continue;
        };
        // What Linux could not move itself stays unfinished however often it is asked.
        let is_over = found.is_empty() && is_unfinished && !is_said_again;
        is_said_again |= is_over;
        if is_over || !found.projects.is_empty() {
            conversation_move::begin(inner, machine);
        }
    }
}

/// When what could not be brought over is tried again: after 2 minutes, 4 more, and so on, at
/// last every hour. Asked every [`RECHECK`].
#[derive(Debug, Default)]
struct Retries {
    waited: u32,
    tries: u32,
}

impl Retries {
    fn is_due(&mut self) -> bool {
        self.waited += 1;
        let is_due = self.waited >= (2_u32 << self.tries).min(60);
        if is_due {
            self.waited = 0;
            self.tries = (self.tries + 1).min(5);
        }
        is_due
    }
}

/// The view Linux has for certain. Once the file server refused a change of the shared folders,
/// it may still be the one before.
fn shown(machine: &Machine) -> Option<ConversationLayout> {
    let ConversationMount::Mounted(layout) = machine.conversations() else {
        return None;
    };
    let served = conversation_status::layout_in(&machine.applied_shares());
    (served.as_ref() == Some(&layout)).then_some(layout)
}

fn places(inner: &Inner, layout: ConversationLayout) -> Places {
    let (paths, id) = (&inner.paths, inner.spec.id);
    Places {
        layout,
        merged: paths.merged_conversations(id),
        origin_log: paths.conversation_origins(id),
        account: id.to_string(),
    }
}

/// `None` when it did not work out in time.
async fn look(layout: &ConversationLayout, may_make: bool, limit: Duration) -> Option<Survey> {
    let layout = layout.clone();
    let looking = tokio::task::spawn_blocking(move || survey(&layout, may_make));
    match tokio::time::timeout(limit, looking).await {
        Ok(Ok(Ok(found))) => Some(found),
        Ok(Ok(Err(error))) => {
            tracing::warn!(%error, "cannot look for conversations the library's cover");
            None
        }
        Ok(Err(error)) => {
            tracing::error!(%error, "looking for conversations the library's cover broke off");
            None
        }
        Err(_) => {
            tracing::warn!("looking for conversations the library's cover takes too long");
            None
        }
    }
}

/// The conversations open in Linux, in lower case; `None` when it does not say.
async fn in_use(inner: &Arc<Inner>) -> Option<HashSet<String>> {
    match tokio::time::timeout(LIVE_LIMIT, open_conversations::read(inner)).await {
        Ok(Ok(open)) => {
            let open = open.into_iter();
            Some(open.map(|open| open.session.to_ascii_lowercase()).collect())
        }
        Ok(Err(error)) => {
            tracing::debug!(error = %chain(&error), "Linux does not say which conversations are open");
            None
        }
        Err(_) => {
            tracing::debug!("Linux takes too long to say which conversations are open");
            None
        }
    }
}

async fn in_use_by_now(inner: &Arc<Inner>) -> Option<HashSet<String>> {
    let until = Instant::now() + ASKING_LIMIT;
    loop {
        let in_use = in_use(inner).await;
        if in_use.is_some() || Instant::now() >= until {
            return in_use;
        }
        tokio::time::sleep(ASKING_PAUSE).await;
    }
}

/// One go, on threads that may block. It stops at the next file once nobody waits for it.
struct Run {
    places: Arc<Places>,
    in_use: Arc<HashSet<String>>,
    writers: Writers,
    clock: Clock,
    counts: parking_lot::Mutex<Counts>,
}

impl Run {
    fn new(places: Places, in_use: HashSet<String>, writers: Writers, limit: Duration) -> Self {
        Self {
            places: Arc::new(places),
            in_use: Arc::new(in_use),
            writers,
            clock: Clock {
                until: std::time::Instant::now() + limit,
                is_stopped: Arc::new(AtomicBool::new(false)),
            },
            counts: parking_lot::Mutex::default(),
        }
    }

    fn counts(&self) -> Counts {
        *self.counts.lock()
    }

    async fn copy(&self, projects: Vec<Project>) -> Vec<Settled> {
        let waiting = projects.len() as u64;
        let copied = self.work(move |merge| merge.copy(projects)).await;
        copied.unwrap_or_else(|| {
            self.counts.lock().waiting += waiting;
            Vec::new()
        })
    }

    async fn put_away(&self, settled: Vec<Settled>) {
        if !settled.is_empty() {
            self.work(move |merge| merge.put_away(settled)).await;
        }
    }

    /// `None` when it did not end in time.
    async fn work<T: Send + 'static>(
        &self,
        work: impl FnOnce(&mut Merge<'_>) -> T + Send + 'static,
    ) -> Option<T> {
        let (places, in_use) = (Arc::clone(&self.places), Arc::clone(&self.in_use));
        let (writers, clock, counts) = (self.writers, self.clock.clone(), self.counts());
        let working = tokio::task::spawn_blocking(move || {
            let mut merge = Merge::new(&places, writers, &in_use, &clock);
            merge.counts = counts;
            let answer = work(&mut merge);
            (answer, merge.counts)
        });
        let until = Instant::from_std(self.clock.until) + GRACE;
        match tokio::time::timeout_at(until, working).await {
            Ok(Ok((answer, counts))) => {
                *self.counts.lock() = counts;
                Some(answer)
            }
            Ok(Err(error)) => {
                tracing::error!(%error, "bringing an account's own conversations over broke off");
                None
            }
            Err(_) => {
                tracing::warn!("bringing an account's own conversations over takes too long");
                None
            }
        }
    }

    /// By numbers alone: names of files are the person's.
    fn log(&self, inner: &Inner) {
        let Counts {
            copied,
            joined,
            present,
            diverged,
            failed,
            waiting,
            retired,
        } = self.counts();
        tracing::info!(
            instance = %inner.spec.id,
            copied,
            joined,
            present,
            diverged,
            failed,
            waiting,
            folders = retired,
            "brought conversations of an account's own into the library; what its folders held is \
             in the backup, with the other version of those that diverged"
        );
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        self.clock.is_stopped.store(true, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_could_not_be_brought_over_is_tried_less_and_less_often() {
        let mut retries = Retries::default();
        let due: Vec<u32> = (1..=250).filter(|_| retries.is_due()).collect();
        assert_eq!(due, [2, 6, 14, 30, 62, 122, 182, 242]);
    }
}
