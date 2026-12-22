//! Someone else operates this computer through a plugin (`docs/plugins.md`〈授權會話〉): who they
//! are, for what the app shows of it outside the main window, which asks the daemon itself: the
//! menu bar extra, plugin windows and the accounts' desktop windows. Each has 「斷開」.

use std::future::Future;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use cm_proto::method::{Method as _, PluginGrantEndNow, PluginGrantsGet};
use cm_proto::{ApiError, Event, PluginGrant, PluginGrantState, PluginGrantTarget};
use tauri::{AppHandle, Manager, Runtime};
use tokio::sync::{Notify, watch};

use crate::link::{ConnectionState, DaemonLink, LinkEvent, remote_refusal};

/// How long an answer may take: a question sent just as the link broke gets none, nor a failure.
const ANSWERED_WITHIN: Duration = Duration::from_secs(10);

/// How long to wait before asking again, each time there was no answer.
const PAUSES: [Duration; 5] = [
    Duration::from_millis(500),
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(4),
    Duration::from_secs(8),
];

/// The session in use, while there is one.
pub(crate) type Operator = Option<Arc<PluginGrant>>;

pub(crate) struct Operated {
    operator: watch::Sender<Operator>,
    /// Whether the person is being asked to let someone in.
    asking: watch::Sender<bool>,
    /// How many changes the daemon told of: an answer asked for before the last is older.
    changes: Mutex<u64>,
}

impl Default for Operated {
    fn default() -> Self {
        Self {
            operator: watch::Sender::new(None),
            asking: watch::Sender::new(false),
            changes: Mutex::new(0),
        }
    }
}

impl Operated {
    pub(crate) fn operator(&self) -> Operator {
        self.operator.borrow().clone()
    }

    pub(crate) fn watch(&self) -> watch::Receiver<Operator> {
        self.operator.subscribe()
    }

    /// Whether the main window has a question up that nothing may cover.
    pub(crate) fn is_asking(&self) -> bool {
        *self.asking.borrow()
    }

    pub(crate) fn watch_asking(&self) -> watch::Receiver<bool> {
        self.asking.subscribe()
    }

    fn changes(&self) -> u64 {
        *self.changes.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The daemon told of a change.
    fn changed(&self, grants: &[PluginGrant]) {
        let mut changes = self.changes.lock().unwrap_or_else(PoisonError::into_inner);
        *changes += 1;
        self.take(grants);
    }

    /// The daemon answered what there is, asked after `asked_after` changes.
    fn answered(&self, grants: &[PluginGrant], asked_after: u64) {
        let changes = self.changes.lock().unwrap_or_else(PoisonError::into_inner);
        if *changes == asked_after {
            self.take(grants);
        }
    }

    /// Keeps the one in use, and whether one waits for the person's answer: that one, and one
    /// that is allowed and yet to start, are the main window's to show.
    fn take(&self, grants: &[PluginGrant]) {
        let asks = grants
            .iter()
            .any(|grant| grant.state == PluginGrantState::Asking);
        self.asking
            .send_if_modified(|asking| std::mem::replace(asking, asks) != asks);
        let active = grants
            .iter()
            .find(|grant| grant.state == PluginGrantState::Active);
        self.operator.send_if_modified(|operator| {
            let is_new = operator.as_deref() != active;
            if is_new {
                *operator = active.cloned().map(Arc::new);
            }
            is_new
        });
    }
}

/// Follows the daemon's sessions: told of every change, and asked for whenever one may have gone
/// unheard. Those of another computer are for that computer's own app to show.
pub(crate) fn follow<R: Runtime>(app: &AppHandle<R>, link: &DaemonLink) {
    if link.is_remote() {
        return;
    }
    let wanted = Arc::new(Notify::new());
    tauri::async_runtime::spawn(keep_asking(app.clone(), link.clone(), Arc::clone(&wanted)));
    let app = app.clone();
    link.add_listener(move |event| {
        if asks_again(event) {
            wanted.notify_one();
        }
        if let LinkEvent::Daemon(Event::PluginGrantsChanged(changed)) = event
            && let Some(operated) = app.try_state::<Operated>()
        {
            operated.changed(&changed.grants);
        }
    });
}

/// Whether a change may have gone unheard. The daemon sends a connection that fell behind a
/// snapshot in place of the events it dropped, and a snapshot leaves sessions out.
fn asks_again(event: LinkEvent<'_>) -> bool {
    matches!(
        event,
        LinkEvent::Connected(_) | LinkEvent::Daemon(Event::Snapshot(_))
    )
}

/// Asks the daemon once for each time it is `wanted`, one question after another.
async fn keep_asking<R: Runtime>(app: AppHandle<R>, link: DaemonLink, wanted: Arc<Notify>) {
    loop {
        wanted.notified().await;
        let Some(operated) = app.try_state::<Operated>() else {
            return;
        };
        let question = || async {
            let asked_after = operated.changes();
            let answer = link.call_typed::<PluginGrantsGet>(()).await?;
            operated.answered(&answer.grants, asked_after);
            Ok(())
        };
        let is_connected = || link.state() == ConnectionState::Connected;
        if let Some(error) = until_answered(question, is_connected).await {
            tracing::warn!(code = %error.code, error = %error.message, "could not learn whether someone else operates this computer");
        }
    }
}

/// Puts `question` until it is answered, a few times at most; the last failure when it gave up.
/// A link that is down ends it too: connecting again asks anew.
pub(crate) async fn until_answered<F>(
    question: impl Fn() -> F,
    is_connected: impl Fn() -> bool,
) -> Option<ApiError>
where
    F: Future<Output = Result<(), ApiError>>,
{
    let mut pauses = PAUSES.into_iter();
    loop {
        let answer = tokio::time::timeout(ANSWERED_WITHIN, question()).await;
        let late = |_| Err(ApiError::internal("no answer in time"));
        let Err(error) = answer.unwrap_or_else(late) else {
            return None;
        };
        if !is_connected() {
            return None;
        }
        let Some(pause) = pauses.next() else {
            return Some(error);
        };
        tokio::time::sleep(pause).await;
    }
}

/// 「斷開」 outside the main window: the session is over at once.
pub(crate) async fn end(link: &DaemonLink, grant: String) -> Result<(), ApiError> {
    if link.is_remote() {
        return Err(remote_refusal(PluginGrantEndNow::NAME));
    }
    link.call_typed::<PluginGrantEndNow>(PluginGrantTarget { grant })
        .await
}

/// 「斷開」 in the menu bar extra. When it can't be done there, the main window comes up, where
/// the bar waits for the background service.
pub(crate) fn end_current<R: Runtime>(app: &AppHandle<R>) {
    let (Some(operated), Some(link)) = (app.try_state::<Operated>(), app.try_state::<DaemonLink>())
    else {
        return;
    };
    let Some(operator) = operated.operator() else {
        return;
    };
    let (app, link) = (app.clone(), link.inner().clone());
    tauri::async_runtime::spawn(async move {
        if let Err(error) = end(&link, operator.id.clone()).await {
            tracing::warn!(code = %error.code, error = %error.message, "could not end a session from the menu bar extra");
            crate::window::reveal(&app);
        }
    });
}

#[cfg(test)]
pub(crate) mod tests;
