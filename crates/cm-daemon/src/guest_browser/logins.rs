use std::sync::Arc;

use cm_proto::Event;
use tokio::sync::broadcast::error::RecvError;

use crate::{daemon::Daemon, handlers};

pub(crate) fn follow_logins(daemon: &Arc<Daemon>) {
    let mut events = daemon.events.subscribe();
    let daemon = Arc::downgrade(daemon);
    let pending = Arc::new(tokio::sync::Semaphore::new(16));
    tokio::spawn(async move {
        loop {
            let Some(current) = daemon.upgrade() else {
                break;
            };
            let event = tokio::select! {
                () = current.shutdown.cancelled() => break,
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
                    // `open_login` hands the page on to the account's Linux and finishes the
                    // request itself.
                    let _ = handlers::browser::open_login(&current, request).await;
                });
            }
        }
    });
}
