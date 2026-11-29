//! `watchDialogs` of `terminalConfirm.ts`.

use super::{DialogAction, dialog_at_bottom};

/// `watchDialogs` without its timer: shown each tail read while a switch waits on the CLI, it
/// acts once, on a dialog that opened after it started. One already open as it starts is
/// someone else's: it waits for that one to close first.
#[derive(Debug)]
pub struct DialogWatch {
    is_armed: bool,
    done: Option<DialogAction>,
}

impl DialogWatch {
    /// Starts watching from `screen`, the tail as the switch goes out.
    pub fn new(screen: &str) -> Self {
        Self {
            is_armed: dialog_at_bottom(screen).is_none(),
            done: None,
        }
    }

    /// What to do now about `screen`, at most once over the watch's life.
    pub fn look(
        &mut self,
        screen: &str,
        decide: impl Fn(&[String]) -> Option<DialogAction>,
    ) -> Option<DialogAction> {
        if self.done.is_some() {
            return None;
        }
        let dialog = dialog_at_bottom(screen);
        if !self.is_armed {
            self.is_armed = dialog.is_none();
            return None;
        }
        self.done = decide(&dialog?);
        self.done
    }

    /// Stops watching, and says what it did with a dialog, if anything.
    pub fn stop(self) -> Option<DialogAction> {
        self.done
    }
}

#[cfg(test)]
mod tests {
    use super::super::screens::*;
    use super::super::{model_decision, show_any_dialog};
    use super::*;

    // confirmEffortChange, one tail read per timer tick.
    #[test]
    fn answers_option_1_once_for_a_dialog_that_opened_after_the_switch_went_out() {
        let mut watch = DialogWatch::new(&joined(&prompt()));
        for _ in 0..3 {
            assert_eq!(watch.look(&joined(&prompt()), effort_low), None);
        }
        let dialog = joined(&effort_dialog("low"));
        assert_eq!(watch.look(&dialog, effort_low), Some(DialogAction::Confirm));
        // Still drawn a moment longer: answered once all the same.
        for _ in 0..5 {
            assert_eq!(watch.look(&dialog, effort_low), None);
        }
        assert_eq!(watch.stop(), Some(DialogAction::Confirm));
    }

    #[test]
    fn types_nothing_at_all_as_it_starts_and_nothing_for_words_quoted_above_the_prompt_box() {
        let mut watch = DialogWatch::new(&joined(&quoted()));
        for _ in 0..10 {
            assert_eq!(watch.look(&joined(&quoted()), effort_low), None);
        }
        assert_eq!(watch.stop(), None);
    }

    #[test]
    fn leaves_a_dialog_already_open_as_it_starts_to_its_owner_and_answers_its_own_after() {
        let dialog = joined(&effort_dialog("low"));
        let mut watch = DialogWatch::new(&dialog);
        for _ in 0..10 {
            assert_eq!(watch.look(&dialog, effort_low), None);
        }
        assert_eq!(watch.look(&joined(&prompt()), effort_low), None);
        assert_eq!(watch.look(&dialog, effort_low), Some(DialogAction::Confirm));
    }

    #[test]
    fn never_answers_a_permission_request_nor_shows_the_terminal_for_it() {
        let mut watch = DialogWatch::new(&joined(&prompt()));
        for _ in 0..10 {
            assert_eq!(watch.look(&joined(&permission()), effort_low), None);
        }
        assert_eq!(watch.stop(), None);
    }

    #[test]
    fn shows_the_terminal_for_an_effort_dialog_it_does_not_know_and_types_nothing() {
        let mut watch = DialogWatch::new(&joined(&prompt()));
        let unknown: Vec<String> = effort_dialog("low")
            .iter()
            .map(|row| row.replace("Yes, switch to low", "Yes, use low"))
            .collect();
        assert_eq!(
            watch.look(&joined(&unknown), effort_low),
            Some(DialogAction::Show)
        );
        assert_eq!(watch.look(&joined(&unknown), effort_low), None);
        assert_eq!(watch.stop(), Some(DialogAction::Show));
    }

    #[test]
    fn shows_the_terminal_for_a_model_switch_a_hook_asked_about_and_types_nothing() {
        let mut watch = DialogWatch::new(&joined(&prompt()));
        assert_eq!(
            watch.look(&joined(&model_dialog()), model_decision),
            Some(DialogAction::Show)
        );
        assert_eq!(watch.stop(), Some(DialogAction::Show));
        assert_eq!(model_decision(&dialog_of(&permission())), None);
    }

    #[test]
    fn shows_the_terminal_for_whatever_the_cli_asks_while_fast_mode_switches() {
        let mut watch = DialogWatch::new(&joined(&prompt()));
        assert_eq!(
            watch.look(&joined(&model_dialog()), show_any_dialog),
            Some(DialogAction::Show)
        );
    }
}
