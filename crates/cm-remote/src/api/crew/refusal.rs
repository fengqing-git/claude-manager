//! Why 協作 refused a request, as the computer's own page words it.

use super::words::words;

words! {
    /// Why 協作 refused a request, as the computer's own page words it.
    CrewRefusal {
        /// What the computer keeps of 協作 could not be read: nothing runs, nothing is lost.
        CrewUnreadable,
        /// A name is empty, too long or taken.
        Name,
        /// The member, or the project, works now.
        Working,
        /// The text looks like it holds a key, token or password.
        Secret,
        /// The lineup was decided already.
        Decided,
        Paused,
        NothingToLand,
        Git,
        /// The question was answered already.
        Answered,
        WorkerGone,
        /// Not as the task stands now.
        NotNow,
        QueueFull,
        Archived,
        /// A slash command goes to the conversation, at the computer.
        Command,
        /// Only the person at the computer may do it.
        NeedsPerson,
        Stopped,
        Empty,
        TooLong,
        TooMany,
        TooManyGoals,
        /// Control characters.
        Control,
        Range,
        Limit,
        Invalid,
        /// Pictures that were not kept any more.
        Gone,
        LeadAccount,
        EngineAccount,
        UnknownMember,
        NotTheProjects,
        NotShareable,
        /// `crew2`: the task is handed in and not merged yet: withdraw the hand-in first.
        HandedIn,
        /// `crew2`: the task has no hand-in to change.
        NoHandIn,
        /// `crew2`: the job or the watch has ended already.
        Ended,
        /// `crew2`: part of the job still runs: try again.
        Active,
    }
}
