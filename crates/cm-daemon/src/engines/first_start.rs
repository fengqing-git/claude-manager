//! Claude Code's first screens (its colours, what to mind) come before anything else where nobody
//! ever went through them in a terminal, or somebody signed out since, whatever it signs in with:
//! a conversation would stand there with nobody to answer (`docs/engines.md`〈第一次開始〉).

use std::sync::atomic::{AtomicBool, Ordering};

use cm_instance::InstanceError;

use super::launch::EngineLaunch;

/// Whether they would hold the account's next conversation, as its sign-ins were last read.
#[derive(Debug, Default)]
pub(crate) struct FirstStart(AtomicBool);

impl FirstStart {
    pub(crate) fn read(&self, is_before: bool) {
        self.0.store(is_before, Ordering::Relaxed);
    }

    /// Before what `launch` decided opens: `finish` says in Linux that they are over. Where it
    /// cannot, the conversation starts all the same and says itself that it stands there.
    pub(crate) async fn settle(
        &self,
        launch: &EngineLaunch,
        finish: impl Future<Output = Result<(), InstanceError>>,
    ) {
        if !launch.is_own_conversation || !self.0.load(Ordering::Relaxed) {
            return;
        }
        match finish.await {
            Ok(()) => self.read(false),
            Err(error) => {
                tracing::warn!(error = %crate::errors::Chain(&error), "Claude Code may open with its first screens");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    fn launch(is_own_conversation: bool) -> EngineLaunch {
        EngineLaunch {
            is_own_conversation,
            ..EngineLaunch::default()
        }
    }

    /// How often `finish` ran for three starts in a row.
    async fn starts(first: &FirstStart, launch: &EngineLaunch, is_fine: bool) -> usize {
        let runs = Cell::new(0);
        for _ in 0..3 {
            let finish = async {
                runs.set(runs.get() + 1);
                if is_fine {
                    Ok(())
                } else {
                    Err(InstanceError::NotRunning)
                }
            };
            first.settle(launch, finish).await;
        }
        runs.get()
    }

    #[tokio::test]
    async fn they_are_over_before_the_first_conversation_and_again_after_a_sign_out() {
        let first = FirstStart::default();
        assert_eq!(starts(&first, &launch(true), true).await, 0, "never read");
        for _ in 0..2 {
            first.read(true);
            assert_eq!(starts(&first, &launch(true), true).await, 1);
        }
        first.read(false);
        assert_eq!(starts(&first, &launch(true), true).await, 0);
    }

    #[tokio::test]
    async fn a_terminal_goes_through_them_itself_and_what_failed_is_tried_again() {
        let first = FirstStart::default();
        first.read(true);
        assert_eq!(starts(&first, &launch(false), true).await, 0);
        assert_eq!(starts(&first, &launch(true), false).await, 3);
        assert_eq!(starts(&first, &launch(true), true).await, 1);
    }
}
