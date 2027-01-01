//! What the agents differ in, as the rest of the daemon asks it: by what it is about, not by which
//! of them it is. What only one of them has, as the words of its own program, stays a `match`
//! where it is used.

use cm_model::Provider;

/// How conversations with one agent behave.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Traits {
    /// It names every new conversation itself: one goes by a stand-in's id until then, and may
    /// get another id where it was lost.
    pub(crate) names_conversations: bool,
    /// Its program runs in a terminal, where the person can answer it and go on. Without one
    /// only the app's own pages show it, and only its runner stops it.
    pub(crate) runs_in_terminal: bool,
    /// An account may have two sign-ins for it, its own and Claude Desktop's, to choose from.
    pub(crate) has_two_sign_ins: bool,
    /// Its records show up in other accounts, on this computer and in Claude Desktop, so one may
    /// be open there as well.
    pub(crate) syncs_conversations: bool,
    /// It tells the past again as a conversation is taken up; none of that is a new turn.
    pub(crate) tells_past_on_opening: bool,
    /// Its plan is ready once the turn is over, and the yes opens another turn.
    pub(crate) plan_ends_turn: bool,
    /// Its models and limits are read from the account, not picked up from what conversations say.
    pub(crate) is_read_by_account: bool,
}

const CLAUDE: Traits = Traits {
    names_conversations: false,
    runs_in_terminal: true,
    has_two_sign_ins: true,
    syncs_conversations: true,
    tells_past_on_opening: false,
    plan_ends_turn: false,
    is_read_by_account: false,
};

const CODEX: Traits = Traits {
    names_conversations: true,
    runs_in_terminal: false,
    has_two_sign_ins: false,
    syncs_conversations: false,
    tells_past_on_opening: true,
    plan_ends_turn: true,
    is_read_by_account: true,
};

const ANTIGRAVITY: Traits = Traits {
    names_conversations: true,
    runs_in_terminal: false,
    has_two_sign_ins: false,
    syncs_conversations: false,
    tells_past_on_opening: true,
    plan_ends_turn: true,
    is_read_by_account: true,
};

pub(crate) const fn traits(of: Provider) -> &'static Traits {
    match of {
        Provider::Claude => &CLAUDE,
        Provider::Codex => &CODEX,
        Provider::Antigravity => &ANTIGRAVITY,
    }
}
