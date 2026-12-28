//! What a goal asks the person beside what it waits for ([`super::crew`]): the questions of its
//! lead and the lines its reports have for them, a card waiting in its lead's chat, and lineups
//! to decide. Each is told once, and so is each reminder of a question's due time, whichever
//! daemon did ([`super::crew_told`]).

use std::collections::{BTreeSet, HashMap};

use cm_proto::{CrewDueStage, CrewGoal, CrewLineup, TeamLineupState};
use jiff::Timestamp;

/// What the change of a goal's asks or lineups comes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Change {
    /// Something new waits.
    New,
    /// Nothing waits any more.
    Gone,
    Same,
}

#[derive(Debug, Default)]
struct Pending {
    project: String,
    /// Asks and a card, by what names them.
    asks: BTreeSet<String>,
    lineups: BTreeSet<String>,
}

impl Pending {
    fn is_empty(&self) -> bool {
        self.asks.is_empty() && self.lineups.is_empty()
    }
}

/// What waits, goal by goal.
#[derive(Debug, Default)]
pub(crate) struct Decisions(HashMap<String, Pending>);

/// What names a lineup among all that waits in its goal.
fn of_lineup(id: &str) -> String {
    format!("lineup:{id}")
}

impl Decisions {
    /// `knows` says whether something was told already, by what names it and when it came.
    pub(crate) fn goal(
        &mut self,
        goal: &CrewGoal,
        knows: impl Fn(&str, Timestamp) -> bool,
    ) -> Change {
        let asks = goal.asks.iter().flat_map(|ask| {
            let reminded = ask.reminded.map(|reminded| {
                let stage = match reminded.stage {
                    CrewDueStage::Soon => "soon",
                    CrewDueStage::Overdue => "overdue",
                };
                (format!("due:{}:{stage}", ask.id), reminded.at)
            });
            std::iter::once((format!("ask:{}", ask.id), ask.at)).chain(reminded)
        });
        let card = goal
            .card_since
            .map(|since| (format!("card:{since}"), since));
        let found: Vec<(String, Timestamp)> = asks.chain(card).collect();
        let before = self.0.get(&goal.id);
        let is_new = found.iter().any(|(key, at)| {
            before.is_none_or(|before| !before.asks.contains(key)) && !knows(key, *at)
        });
        let found = found.into_iter().map(|(key, _)| key).collect();
        self.change(&goal.id, &goal.project, is_new, |pending| {
            pending.asks = found;
        })
    }

    pub(crate) fn lineup(
        &mut self,
        lineup: &CrewLineup,
        knows: impl Fn(&str, Timestamp) -> bool,
    ) -> Change {
        let is_pending = lineup.state == TeamLineupState::Pending;
        let is_known = self
            .0
            .get(&lineup.goal)
            .is_some_and(|pending| pending.lineups.contains(&lineup.id))
            || knows(&of_lineup(&lineup.id), lineup.created_at);
        let is_new = is_pending && !is_known;
        self.change(&lineup.goal, &lineup.project, is_new, |pending| {
            if is_pending {
                pending.lineups.insert(lineup.id.clone());
            } else {
                pending.lineups.remove(&lineup.id);
            }
        })
    }

    fn change(
        &mut self,
        goal: &str,
        project: &str,
        is_new: bool,
        edit: impl FnOnce(&mut Pending),
    ) -> Change {
        let mut pending = self.0.remove(goal).unwrap_or_default();
        let was_empty = pending.is_empty();
        pending.project = project.to_owned();
        edit(&mut pending);
        if pending.is_empty() {
            return match was_empty {
                true => Change::Same,
                false => Change::Gone,
            };
        }
        self.0.insert(goal.to_owned(), pending);
        match is_new {
            true => Change::New,
            false => Change::Same,
        }
    }

    pub(crate) fn has(&self, goal: &str) -> bool {
        self.0.contains_key(goal)
    }

    /// All that waits in `goal`, by what names it.
    pub(crate) fn waiting(&self, goal: &str) -> BTreeSet<String> {
        let Some(pending) = self.0.get(goal) else {
            return BTreeSet::new();
        };
        let lineups = pending.lineups.iter().map(|id| of_lineup(id));
        pending.asks.iter().cloned().chain(lineups).collect()
    }

    /// The goal went: whether anything of it waited.
    pub(crate) fn remove(&mut self, goal: &str) -> bool {
        self.0.remove(goal).is_some()
    }

    /// The goals something waits in, each with its project.
    pub(crate) fn goals(&self) -> impl Iterator<Item = (&String, &String)> {
        self.0
            .iter()
            .map(|(goal, pending)| (goal, &pending.project))
    }
}
