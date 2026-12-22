//! An app that the background service opened only for a small window of its own
//! (`--in-background`): the person had closed it, so it closes again once the last of those
//! windows has been gone for a while. From the moment its main window shows, it is an app like
//! any other and stays.

use std::time::Duration;

use tauri::{AppHandle, Manager, Runtime};
use tokio::time::Instant;

use crate::linked_window::parent::LinkedWindows;
use crate::plugin_ui::floating::FloatingWindows;
use crate::{lifecycle, notice_window, voice, window};

const PATIENCE: Duration = Duration::from_secs(60);
const LOOK_EVERY: Duration = Duration::from_secs(2);

pub(crate) fn once_done<R: Runtime>(app: &AppHandle<R>) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let mut idle = Idle::new(Instant::now());
        loop {
            tokio::time::sleep(LOOK_EVERY).await;
            if lifecycle::has_shown(&app) {
                return;
            }
            if idle.look(Instant::now(), has_small_windows(&app)) {
                tracing::info!("the last small window is gone; closing the app again");
                app.exit(0);
                return;
            }
        }
    });
}

fn has_small_windows<R: Runtime>(app: &AppHandle<R>) -> bool {
    let has_floating = app
        .try_state::<FloatingWindows>()
        .is_some_and(|windows| !windows.is_empty());
    let has_linked = app
        .try_state::<LinkedWindows>()
        .is_some_and(|windows| !windows.is_empty());
    has_floating
        || has_linked
        || notice_window::is_shown(app)
        || app.webview_windows().into_iter().any(|(label, window)| {
            label != window::MAIN
                && !voice::is_capsule(&label)
                && !notice_window::is_notice(&label)
                && window.is_visible().unwrap_or(true)
        })
}

/// Since when nothing of the app has been on screen.
struct Idle(Instant);

impl Idle {
    fn new(now: Instant) -> Self {
        Self(now)
    }

    /// Whether it has been long enough.
    fn look(&mut self, now: Instant, is_busy: bool) -> bool {
        if is_busy {
            self.0 = now;
        }
        now.saturating_duration_since(self.0) >= PATIENCE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn leaves_a_minute_after_the_last_small_window() {
        let mut idle = Idle::new(Instant::now());
        for _ in 0..100 {
            tokio::time::advance(LOOK_EVERY).await;
            assert!(!idle.look(Instant::now(), true));
        }
        tokio::time::advance(PATIENCE - Duration::from_secs(1)).await;
        assert!(!idle.look(Instant::now(), false));
        // Another one came in time.
        assert!(!idle.look(Instant::now(), true));
        tokio::time::advance(PATIENCE - Duration::from_secs(1)).await;
        assert!(!idle.look(Instant::now(), false));
        tokio::time::advance(Duration::from_secs(1)).await;
        assert!(idle.look(Instant::now(), false));
    }
}
