//! Conversations the daemon runs itself (`docs/daemon-chat/stage2.md`): the chat service that
//! the local `chat.*` methods and, later, the phones' remote API call, over the runners that
//! run each chat host's conversation: one runner per host owns the engine's conversation and
//! opens the host's bridge and `claude` itself, reached through a [`handle::RunnerHandle`].
//!
//! [`ChatService`] is the in-process interface: opening a conversation as a viewer, the list and
//! the history, images, starting, commands, the desktop's own state and questions for the
//! bridge, and a broadcast of what changed. It knows nothing of IPC: [`handlers`] and [`stream`]
//! are the local protocol's side of it.

mod answered;
mod archive;
mod ask;
pub(crate) mod claims;
mod commands;
pub(crate) mod current;
mod desktop;
mod earlier_texts;
mod effects;
pub(crate) mod engine_switch;
mod feed;
mod follow;
mod guest;
pub(crate) mod handle;
pub(crate) mod handlers;
mod hidden;
mod history;
mod images;
mod keys;
pub(crate) mod known_controls;
mod known_recall;
pub(crate) mod launch;
mod list;
mod monitor;
mod opening;
mod owners;
mod paging;
pub(crate) mod persist;
pub(crate) mod phone_fit;
mod phone_hosts;
#[cfg(all(feature = "fake", unix))]
pub(crate) mod probe;
mod queue;
mod record_lookup;
pub(crate) mod recovery;
mod refusals;
mod resume;
mod runner;
pub(crate) mod runners;
mod running_tasks;
#[cfg(all(feature = "fake", unix))]
pub(crate) mod scripted;
mod service;
mod start;
pub(crate) mod stream;
mod supervisor;
mod take_up;
mod team_chats;
mod viewers;
mod worktree;
mod worktree_paths;
mod worktree_start;

pub(crate) use archive::{Archive, DaemonArchive};
pub(crate) use queue::ChatPush as ViewerPush;
pub(crate) use record_lookup::has_record_here;
pub(crate) use service::{ChatChange, ChatService, Live, Surroundings, Watch};
pub(crate) use take_up::{ModeFor, PhoneTakeUp, TakenUp};
pub(crate) use team_chats::TeamStart;
pub(crate) use viewers::Viewer;

use cm_proto::ApiError;

/// `invalid_request` with the contract's `reason: unsupported`.
pub(crate) fn unsupported() -> ApiError {
    ApiError::invalid_request("the daemon does not run this conversation")
        .with_param("reason", "unsupported")
}

/// `chat.start` while new conversations run on the app's engine: `engineOff` when the person
/// (or the build's default) chose it, `enginePaused` when the server turned the daemon's off.
pub(crate) fn engine_refusal(reason: cm_model::ChatEngineReason) -> ApiError {
    let why = match reason {
        cm_model::ChatEngineReason::Server => "enginePaused",
        cm_model::ChatEngineReason::Preference | cm_model::ChatEngineReason::Build => "engineOff",
    };
    ApiError::invalid_request("new conversations run on the app's own engine")
        .with_param("reason", why)
}

/// Tells clients what changed, looks the service over now and then, and follows the server's
/// word on the engine, for as long as the daemon runs.
pub(crate) fn follow(
    service: &std::sync::Arc<ChatService>,
    events: crate::events::EventBus,
    features: tokio::sync::watch::Receiver<engine_switch::FeatureWord>,
    shutdown: tokio_util::sync::CancellationToken,
) {
    engine_switch::follow(
        std::sync::Arc::clone(&service.surroundings.switch),
        features,
        shutdown.clone(),
    );
    let task_events = events.clone();
    let mut changes = service.subscribe();
    let stop = shutdown.clone();
    tokio::spawn(async move {
        loop {
            let change = tokio::select! {
                () = stop.cancelled() => return,
                change = changes.recv() => change,
            };
            match change {
                Ok(ChatChange::Listed(entry)) => events.publish(cm_proto::Event::ChatListChanged(
                    Box::new(cm_proto::chat::ChatListChanged { entry: *entry }),
                )),
                Ok(ChatChange::Gone(_)) => {}
                Err(tokio::sync::broadcast::error::RecvError::Lagged(skipped)) => {
                    tracing::warn!(skipped, "list changes were dropped");
                }
                Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
            }
        }
    });
    let mut tasks = service.subscribe_tasks();
    let stop = shutdown.clone();
    let lagged = std::sync::Arc::downgrade(service);
    tokio::spawn(async move {
        let mut told = running_tasks::Told::default();
        loop {
            let change = tokio::select! {
                () = stop.cancelled() => return,
                change = tasks.recv() => change,
            };
            match change {
                Ok(change) => {
                    told.saw(&change);
                    task_events.publish(cm_proto::Event::ChatTasks(Box::new(change)));
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(skipped)) => {
                    // The app keeps what it was told: every list again, as it is now.
                    tracing::warn!(
                        skipped,
                        "running task changes were dropped; telling them all again"
                    );
                    let Some(service) = lagged.upgrade() else {
                        return;
                    };
                    for change in told.resync(service.all_running_tasks()) {
                        task_events.publish(cm_proto::Event::ChatTasks(Box::new(change)));
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
            }
        }
    });
    let service = std::sync::Arc::downgrade(service);
    tokio::spawn(async move {
        loop {
            let Some(every) = service.upgrade().map(|service| service.tick()) else {
                return;
            };
            tokio::select! {
                () = shutdown.cancelled() => return,
                () = tokio::time::sleep(every) => {}
            }
            let Some(service) = service.upgrade() else {
                return;
            };
            service.sweep(tokio::time::Instant::now());
        }
    });
}
