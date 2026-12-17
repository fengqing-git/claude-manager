//! While someone else operates this computer (`crate::operated`), the app's bar above Linux's
//! windows says who they are, for how long, and has 「斷開」.

use cm_desktop_wire::WindowId;
use tauri::{AppHandle, Manager};
use tokio::sync::watch;

use super::Session;
use crate::operated::{Operated, Operator};

/// Who operates this computer, one after another.
pub(super) struct Operators(Option<watch::Receiver<Operator>>);

impl Operators {
    pub(super) fn of(app: &AppHandle) -> Self {
        Self(app.try_state::<Operated>().map(|operated| operated.watch()))
    }

    pub(super) fn now(&mut self) -> Operator {
        self.0
            .as_mut()
            .and_then(|operator| operator.borrow_and_update().clone())
    }

    /// The next one, or nobody any more; never comes without any to follow.
    pub(super) async fn next(&mut self) -> Operator {
        if let Some(operator) = &mut self.0
            && operator.changed().await.is_ok()
        {
            return self.now();
        }
        std::future::pending().await
    }
}

impl Session {
    /// The strip comes or goes with the bar: the window keeps its size, and Linux has what is
    /// left of it.
    pub(super) fn operator_changed(&mut self, operator: Operator) {
        let had_bar = self.has_bar();
        self.bar.operator = operator;
        let toplevels: Vec<WindowId> = self.windows.keys().copied().collect();
        for toplevel in toplevels {
            self.tell_bar(toplevel);
            if had_bar != self.has_bar() {
                self.apply_limits(toplevel);
                self.read_state(toplevel);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use cm_proto::PluginGrantState;

    use super::*;
    use crate::operated::tests::{grant, tell};

    #[tokio::test(start_paused = true)]
    async fn a_session_hears_of_each_operator_and_waits_in_between() {
        const LONG: Duration = Duration::from_secs(600);
        let operated = Operated::default();
        let mut operators = Operators(Some(operated.watch()));
        assert!(operators.now().is_none());
        tell(&operated, &[grant("a", PluginGrantState::Active)]);
        assert_eq!(operators.next().await.unwrap().id, "a");
        assert!(
            tokio::time::timeout(LONG, operators.next()).await.is_err(),
            "the same one is told once"
        );
        tell(&operated, &[]);
        assert!(operators.next().await.is_none());

        let mut nobody = Operators(None);
        assert!(nobody.now().is_none());
        assert!(tokio::time::timeout(LONG, nobody.next()).await.is_err());
    }
}
