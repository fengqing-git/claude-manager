//! The words of 協作 the computer's third phone version added (`crew3`), spelled as the
//! computer's own protocol spells them. Only a phone given `crew3` reads any of them.

use super::words::words;

words! {
    /// How soon 駕駛員 needs an answer; what waits for the person goes in this order, then the
    /// oldest first. Left out: normal.
    CrewUrgency {
        High,
        Normal,
        Low,
    }

    /// How near a question's due time is.
    CrewDueStage {
        Soon,
        Overdue,
    }

    /// What a finished task's work came to.
    CrewTaskResult {
        /// Merged, and in the work branch.
        Landed,
        /// Done and not in the work branch yet: done or handed in and not taken in, or merged
        /// into the goal's branch, which has not landed since.
        Unlanded,
        /// Closed without being merged: accepted, kept or discarded.
        Unmerged,
    }

    /// Where tasks wait on their way into the work branch.
    CrewFlowStep {
        /// Not started for want of a seat, quota, capacity, a conversation or memory.
        Start,
        /// For 駕駛員: done to look at, stopped, or asking it.
        Lead,
        /// For the person.
        You,
        /// Handed in, in the project's merge queue.
        Queue,
        /// Merged into the goal's branch, which has not landed yet.
        Land,
    }

    /// The work branch as the project's merge queue last said.
    CrewBranchState {
        Green,
        Red,
    }

    /// What a project's dashboard says of the work as a whole.
    CrewDashboardStatus {
        Green,
        Red,
    }

    /// The way a metric gets better.
    CrewMetricBetter {
        Up,
        Down,
    }

    /// What went wrong the last time the dashboard command ran.
    CrewDashboardProblemKind {
        /// It could not be started.
        NotRun,
        /// It did not end within 60 seconds.
        TimedOut,
        /// It ended with `code` other than 0, or by a signal (no `code`).
        Exited,
        /// What it printed is not what a dashboard reads.
        NotJson,
        /// The metric at `metric` is left out, for `fault`.
        Metric,
        /// It printed `count` metrics: the first are kept.
        TooMany,
        /// Its status is neither green nor red, so none is shown.
        Status,
    }

    /// What is wrong with a metric the dashboard command printed.
    CrewMetricFault {
        NotObject,
        Key,
        Repeated,
        Value,
        Better,
    }
}

impl CrewUrgency {
    /// Normal is left out.
    pub(crate) fn is_normal(word: &Option<Self>) -> bool {
        word.is_none_or(|word| word == Self::Normal)
    }
}
