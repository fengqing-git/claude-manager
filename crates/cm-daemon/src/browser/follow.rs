use std::sync::Arc;

use cm_proto::{BrowserState, Event};
use tokio::sync::broadcast::error::RecvError;

use crate::{daemon::Daemon, handlers};

pub(crate) fn follow(daemon: &Arc<Daemon>) {
    let mut events = daemon.events.subscribe();
    let daemon = Arc::downgrade(daemon);
    let pending = Arc::new(tokio::sync::Semaphore::new(16));
    tokio::spawn(async move {
        let mut refresh = tokio::time::interval(std::time::Duration::from_millis(500));
        refresh.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            let Some(current) = daemon.upgrade() else {
                break;
            };
            let event = tokio::select! {
                () = current.shutdown.cancelled() => break,
                _ = refresh.tick() => {
                    current.browsers.refresh().await;
                    continue;
                },
                event = events.recv() => event,
            };
            let requests = match event {
                Ok(Event::LoginRequested(request)) => vec![request],
                Err(RecvError::Lagged(_)) => current.logins.pending(),
                Err(RecvError::Closed) => break,
                _ => continue,
            };
            for request in requests {
                let Ok(permit) = Arc::clone(&pending).try_acquire_owned() else {
                    continue;
                };
                let current = Arc::clone(&current);
                tokio::spawn(async move {
                    let _permit = permit;
                    if !current
                        .logins
                        .pending()
                        .iter()
                        .any(|pending| pending.request_id == request.request_id)
                    {
                        return;
                    }
                    let request_id = request.request_id;
                    // With the browser in the account's Linux, `open_login` hands the page on,
                    // finishes the request itself and answers that none runs here.
                    let result = handlers::browser::open_login(&current, request).await;
                    if matches!(result, Ok(status) if status.state == BrowserState::Running) {
                        current
                            .logins
                            .finish(request_id, cm_proto::LoginOutcome::Dismissed);
                    }
                });
            }
        }
    });
}
