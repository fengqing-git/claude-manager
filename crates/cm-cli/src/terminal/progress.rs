use std::io::IsTerminal;
use std::time::Duration;

use cm_proto::BootPhase;
use indicatif::{ProgressBar, ProgressDrawTarget, ProgressStyle};

use crate::i18n::Texts;
use crate::labels::phase_label;

const TICK: Duration = Duration::from_millis(100);

/// Shows the real boot phase on stderr while an account starts, when stderr is a terminal.
pub(crate) struct BootSpinner {
    bar: Option<ProgressBar>,
    texts: Texts,
    name: String,
}

impl BootSpinner {
    pub(crate) fn new(texts: Texts, name: &str) -> Self {
        let bar = std::io::stderr().is_terminal().then(|| {
            let bar = ProgressBar::with_draw_target(None, ProgressDrawTarget::stderr());
            bar.set_style(ProgressStyle::default_spinner());
            bar.set_message(texts.format("progress.starting", &[("name", &name)]));
            bar.enable_steady_tick(TICK);
            bar
        });
        Self {
            bar,
            texts,
            name: name.to_owned(),
        }
    }

    pub(crate) fn phase(&self, phase: BootPhase) {
        if let Some(bar) = &self.bar {
            let label = phase_label(self.texts, phase);
            bar.set_message(
                self.texts
                    .format("progress.phase", &[("name", &self.name), ("phase", &label)]),
            );
        }
    }

    /// Removes the spinner line.
    pub(crate) fn finish(&self) {
        if let Some(bar) = &self.bar {
            bar.finish_and_clear();
        }
    }
}

impl Drop for BootSpinner {
    fn drop(&mut self) {
        self.finish();
    }
}
