//! Runs the desktop on the main thread and lets async code call it.

use std::sync::mpsc;

use tokio::sync::oneshot;

use super::Desktop;

type Call = Box<dyn FnOnce(&mut dyn Desktop) + Send>;

/// The desktop thread ended (the process is shutting down).
#[derive(Debug, thiserror::Error)]
#[error("the desktop is no longer available")]
pub(crate) struct DesktopGone;

#[derive(Clone)]
pub(crate) struct DesktopHandle {
    calls: mpsc::Sender<Call>,
}

impl DesktopHandle {
    /// Runs `work` on the desktop thread, after any calls queued before it.
    pub(crate) async fn call<T, F>(&self, work: F) -> Result<T, DesktopGone>
    where
        T: Send + 'static,
        F: FnOnce(&mut dyn Desktop) -> T + Send + 'static,
    {
        let (reply, answer) = oneshot::channel();
        let call: Call = Box::new(move |desktop| {
            let _ = reply.send(work(desktop));
        });
        self.calls.send(call).map_err(|_| DesktopGone)?;
        answer.await.map_err(|_| DesktopGone)
    }
}

/// A handle for async code and the loop to run on the main thread. The loop returns once
/// every handle is dropped.
pub(crate) fn run_desktop() -> (DesktopHandle, impl FnOnce(Box<dyn Desktop>)) {
    let (calls, queue) = mpsc::channel::<Call>();
    let run = move |mut desktop: Box<dyn Desktop>| {
        while let Ok(call) = queue.recv() {
            call(desktop.as_mut());
        }
    };
    (DesktopHandle { calls }, run)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::{
        AppInfo, AppTarget, CaptureTarget, Display, ElementRef, Frame, KeyCombo, LaunchRequest,
        Permissions, PlatformError, Point, PointerAction, SystemInfo, TreeLimits, UiAction, UiNode,
        UiQuery, UiTarget, WindowInfo,
    };

    struct Counter(u32);

    impl Desktop for Counter {
        fn system(&mut self) -> SystemInfo {
            self.0 += 1;
            SystemInfo {
                os: format!("call {}", self.0),
                machine: String::new(),
            }
        }
        fn permissions(&mut self) -> Permissions {
            Permissions::default()
        }
        fn ensure_screen(&mut self) -> Result<(), PlatformError> {
            Ok(())
        }
        fn displays(&mut self) -> Result<Vec<Display>, PlatformError> {
            Ok(Vec::new())
        }
        fn windows(&mut self) -> Result<Vec<WindowInfo>, PlatformError> {
            Ok(Vec::new())
        }
        fn apps(&mut self) -> Result<Vec<AppInfo>, PlatformError> {
            Ok(Vec::new())
        }
        fn capture(&mut self, _: &CaptureTarget) -> Result<Frame, PlatformError> {
            Err(PlatformError::Unsupported("test"))
        }
        fn cursor(&mut self) -> Result<Point, PlatformError> {
            Ok(Point { x: 0.0, y: 0.0 })
        }
        fn owner_at(&mut self, _: Point) -> Result<Option<u32>, PlatformError> {
            Ok(None)
        }
        fn ui_tree(&mut self, _: &UiTarget, _: TreeLimits) -> Result<Vec<UiNode>, PlatformError> {
            Ok(Vec::new())
        }
        fn ui_find(
            &mut self,
            _: &UiTarget,
            _: &UiQuery,
            _: usize,
        ) -> Result<Vec<UiNode>, PlatformError> {
            Ok(Vec::new())
        }
        fn ui_act(&mut self, _: ElementRef, _: &UiAction) -> Result<(), PlatformError> {
            Ok(())
        }
        fn pointer(&mut self, _: &PointerAction) -> Result<(), PlatformError> {
            Ok(())
        }
        fn type_text(&mut self, _: &str) -> Result<(), PlatformError> {
            Ok(())
        }
        fn press_keys(&mut self, _: &KeyCombo, _: u32) -> Result<(), PlatformError> {
            Ok(())
        }
        fn clipboard_text(&mut self) -> Result<Option<String>, PlatformError> {
            Ok(None)
        }
        fn set_clipboard_text(&mut self, _: &str) -> Result<(), PlatformError> {
            Ok(())
        }
        fn launch(&mut self, _: &LaunchRequest) -> Result<u32, PlatformError> {
            Ok(1)
        }
        fn activate(&mut self, _: &AppTarget) -> Result<(), PlatformError> {
            Ok(())
        }
        fn quit(&mut self, _: &AppTarget, _: bool) -> Result<(), PlatformError> {
            Ok(())
        }
    }

    #[test]
    fn runs_calls_in_order_on_the_desktop_thread_and_stops_with_the_handles() {
        let (handle, run) = run_desktop();
        let desktop = std::thread::spawn(move || run(Box::new(Counter(0))));
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let answers = runtime.block_on(async {
            let first = handle.call(|desktop| desktop.system().os).await.unwrap();
            let second = handle.call(|desktop| desktop.system().os).await.unwrap();
            (first, second)
        });
        assert_eq!(answers, ("call 1".to_owned(), "call 2".to_owned()));
        drop(handle);
        desktop.join().unwrap();
    }
}
