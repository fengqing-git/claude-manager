//! A switch of the model, the effort or both that the conversation this one was opened from asks
//! for. It waits for the end of a turn that runs; what is chosen here meanwhile makes it void.

use crate::conversation::{SwitchPart, SwitchReport, SwitchStanding, WantedSwitch};

#[derive(Debug, Clone, Default)]
pub(super) struct Wanted {
    report: SwitchReport,
    /// The model is one the asker's own list has: where the list here does not, it is turned
    /// down. Any other, which the asker itself runs on, is `agy`'s to judge.
    is_from_menu: bool,
    /// It came to nothing after whoever asked was told that it waits.
    has_failed_late: bool,
}

fn asked(value: String) -> SwitchPart {
    SwitchPart {
        value,
        standing: SwitchStanding::Waiting,
    }
}

/// The value of a part that has yet to go.
fn waiting(part: &Option<SwitchPart>) -> Option<&str> {
    part.as_ref()
        .filter(|part| part.standing == SwitchStanding::Waiting)
        .map(|part| part.value.as_str())
}

/// It came into force, or what it asked for `is_so` by now.
fn is_met(part: &SwitchPart, is_so: impl Fn(&str) -> bool) -> bool {
    part.standing.is_in_force() || (!part.standing.is_open() && is_so(&part.value))
}

impl Wanted {
    /// The newer word on each part counts; a part it does not name still goes, an effort after
    /// the newer model.
    pub(super) fn ask(&mut self, wanted: WantedSwitch) {
        let before = std::mem::take(&mut self.report);
        let before = if before.is_open() {
            before
        } else {
            SwitchReport::default()
        };
        self.has_failed_late = false;
        self.report = match (wanted.model, wanted.effort) {
            (Some(model), effort) => {
                self.is_from_menu = wanted.is_from_menu;
                SwitchReport {
                    model: Some(asked(model)),
                    effort: effort
                        .or_else(|| before.effort.map(|part| part.value))
                        .map(asked),
                }
            }
            (None, effort) => SwitchReport {
                model: before.model,
                effort: effort.map(asked).or(before.effort),
            },
        };
    }

    pub(super) fn model(&self) -> Option<&str> {
        waiting(&self.report.model)
    }

    /// The model that waits, where only a list that has it will do.
    pub(super) fn listed_model(&self) -> Option<&str> {
        self.model().filter(|_| self.is_from_menu)
    }

    pub(super) fn effort(&self) -> Option<&str> {
        waiting(&self.report.effort)
    }

    /// The model, if it is still open, comes to `standing`.
    pub(super) fn settle_model(&mut self, standing: SwitchStanding) {
        let Some(model) = &mut self.report.model else {
            return;
        };
        if !model.standing.is_open() {
            return;
        }
        // The effort was chosen for that model.
        if standing.is_failure()
            && let Some(effort) = &mut self.report.effort
            && effort.standing.is_open()
        {
            effort.standing = SwitchStanding::LeftOut;
        }
        self.has_failed_late |= standing.is_failure() && model.standing == SwitchStanding::Asked;
        model.standing = standing;
    }

    pub(super) fn settle_effort(&mut self, standing: SwitchStanding) {
        if let Some(effort) = &mut self.report.effort
            && effort.standing.is_open()
        {
            self.has_failed_late |=
                standing.is_failure() && effort.standing == SwitchStanding::Asked;
            effort.standing = standing;
        }
    }

    /// What waited goes to `agy` next.
    pub(super) fn note_asked(&mut self) {
        let report = &mut self.report;
        for part in report.model.iter_mut().chain(&mut report.effort) {
            if part.standing == SwitchStanding::Waiting {
                part.standing = SwitchStanding::Asked;
            }
        }
    }

    /// All that is open comes to `standing`.
    pub(super) fn settle(&mut self, standing: &SwitchStanding) {
        self.settle_model(standing.clone());
        self.settle_effort(standing.clone());
    }

    /// What became of the last switch asked for; none when none was.
    pub(super) fn report(&self) -> Option<&SwitchReport> {
        let report = &self.report;
        (report.model.is_some() || report.effort.is_some()).then_some(report)
    }

    /// The report while something of it waits, or where it came to nothing and what it asked for
    /// is not so by now either.
    pub(super) fn unmet(
        &self,
        is_model: impl Fn(&str) -> bool,
        is_effort: impl Fn(&str) -> bool,
    ) -> Option<&SwitchReport> {
        let (model, effort) = (self.report.model.as_ref(), self.report.effort.as_ref());
        let is_all_met = model.is_none_or(|part| is_met(part, is_model))
            && effort.is_none_or(|part| is_met(part, is_effort));
        (!is_all_met).then_some(&self.report)
    }

    pub(super) fn note_late_failure(&mut self) {
        self.has_failed_late = true;
    }

    /// The report of a switch that failed after whoever asked was told that it waits; once.
    pub(super) fn take_late_failure(&mut self) -> Option<SwitchReport> {
        std::mem::take(&mut self.has_failed_late).then(|| self.report.clone())
    }
}
