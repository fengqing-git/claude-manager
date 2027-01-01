//! When `agy` cannot read an answer of the service, or it broke off, it asks again by itself, up
//! to nine times over two and a half minutes, and each time says what it got so far as if that
//! were one more thing said; to an answer with nothing in it it asks on without an end. No word of
//! it comes, and every time is paid for. What gives it away is the order of what does come: a turn
//! that nobody called on again has nothing to add right behind an answer. A hook of the person's
//! may send the model on there, unheard as well; but then it is asked with more than before,
//! where another attempt asks the very same, and the service counts what it was asked with.

/// So many in a row came to nothing, and the turn is stopped as the next one begins.
const MAX_FAILED: u8 = 3;
/// Answers without a word or a call.
const MAX_EMPTY: u8 = 10;
/// The same where subagents answer as well, which are not heard.
const MAX_EMPTY_WOKEN: u8 = 40;

/// What a piece of a reply is part of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    /// The one that is being said.
    Same,
    New,
    /// Another attempt at the one before; [`Count::Another`] may take that back.
    Again,
    /// It has been asked often enough.
    TooOften,
}

/// What the service's count of an answer says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Count {
    Fine,
    /// The same was asked again: the answer before it had come to nothing.
    Attempt,
    /// What was taken for an attempt at the answer before was one more.
    Another,
    /// There have been too many of nothing.
    TooMany,
}

/// The order of what was heard in a turn.
#[derive(Debug, Clone, Default)]
pub(crate) struct Attempts {
    /// The step said last.
    step: Option<String>,
    /// The model may be called on again by what is not heard.
    may_be_woken: bool,
    /// Others may answer in the turn, and are not heard.
    has_helpers: bool,
    /// What the service was asked with under this message, all in all.
    asked: u64,
    /// Since something was last done, or said by somebody else.
    since: Since,
}

#[derive(Debug, Clone, Default)]
struct Since {
    /// How many steps were said.
    steps: u32,
    /// How many counts came. Now and then one comes just before its answer, or behind the next.
    counts: u32,
    /// One came behind the step said last.
    is_counted: bool,
    /// Counts in a row, with nothing between them.
    empty: u8,
    /// What the service was asked with for the last count, where it says so.
    prompt: Option<u64>,
    /// That grew: the model is sent on.
    is_sent_on: bool,
    /// The last step is taken for another attempt, and nothing proves it yet.
    is_guess: bool,
    failed: u8,
}

impl Attempts {
    /// Under a message that `asked` was told of already: the model was called on again for it.
    pub(crate) fn behind(asked: u64) -> Self {
        Self {
            may_be_woken: true,
            has_helpers: true,
            asked,
            ..Self::default()
        }
    }

    /// `counts_come`: this service's count comes behind each of its answers.
    pub(crate) fn said(&mut self, step: &str, counts_come: bool) -> Step {
        if self.step.as_deref() == Some(step) {
            return Step::Same;
        }
        self.step = Some(step.to_owned());
        let since = &mut self.since;
        let is_behind = since.steps > 0;
        let is_counted = std::mem::replace(&mut since.is_counted, false);
        since.steps = since.steps.saturating_add(1);
        since.empty = 0;
        let is_again = is_behind
            && !since.is_sent_on
            && match (is_counted, self.may_be_woken) {
                (false, false) => true,
                (false, true) => counts_come,
                (true, false) => since.prompt.is_some(),
                // Whoever calls on it has something to say: the model is asked with more then.
                (true, true) => since.failed > 0,
            };
        if !is_again {
            since.failed = 0;
            since.is_guess = false;
            return Step::New;
        }
        since.failed = since.failed.saturating_add(1);
        if since.failed >= MAX_FAILED {
            return Step::TooOften;
        }
        since.is_guess = true;
        Step::Again
    }

    /// The service's count of an answer: `asked` is all it was asked with under this message.
    pub(crate) fn counted(&mut self, asked: u64) -> Count {
        // It begins anew with a message of its own.
        let prompt = asked.checked_sub(self.asked).unwrap_or(asked);
        self.asked = asked;
        let since = &mut self.since;
        since.counts = since.counts.saturating_add(1);
        since.empty = since.empty.saturating_add(1);
        since.is_counted = true;
        let prompt = Some(prompt).filter(|prompt| *prompt > 0);
        let before = std::mem::replace(&mut since.prompt, prompt);
        let is_same = before.and_then(|before| Some(before == prompt?));
        if is_same == Some(false) {
            since.is_sent_on = true;
            since.failed = 0;
            if std::mem::take(&mut since.is_guess) {
                return Count::Another;
            }
        }
        let most = if self.has_helpers {
            MAX_EMPTY_WOKEN
        } else {
            MAX_EMPTY
        };
        if since.empty > most {
            return Count::TooMany;
        }
        if is_same == Some(true) {
            since.is_sent_on = false;
            since.is_guess = false;
            since.failed = since.failed.max(1);
            return Count::Attempt;
        }
        Count::Fine
    }

    /// An answer was counted, and nobody says with how much.
    pub(crate) fn counted_somehow(&mut self) {
        self.since.counts = self.since.counts.saturating_add(1);
        self.since.is_counted = true;
    }

    /// All that was said is counted, so that nothing more of it comes.
    pub(crate) fn has_answered(&self) -> bool {
        self.since.steps > 0 && self.since.counts >= self.since.steps
    }

    /// The model said something since a tool last did.
    pub(crate) fn has_said(&self) -> bool {
        self.since.steps > 0
    }

    /// Whether a count came behind words, as it does where the service's answers have one.
    pub(crate) fn has_counted_words(&self) -> bool {
        self.since.steps > 0 && self.since.is_counted
    }

    /// A subagent did something: counts are its own then. What the model says goes on as it was.
    pub(crate) fn helper_worked(&mut self) {
        self.since.empty = 0;
    }

    /// A tool did something, the model was given a message, or the turn is over.
    /// Whether what was said last was taken for another attempt and may as well be an answer of
    /// its own: it goes for one then, so that nothing said is lost.
    pub(crate) fn worked(&mut self, counts_come: bool) -> bool {
        let since = std::mem::take(&mut self.since);
        let is_one_uncounted = counts_come && since.counts < since.steps;
        since.is_guess && !is_one_uncounted
    }

    /// From here on the model may be called on again without a word of why: by a timer, or a
    /// command in the background.
    pub(crate) fn may_be_woken(&mut self) {
        self.may_be_woken = true;
    }

    /// The same, by a subagent or a goal: these ask the service as well.
    pub(crate) fn has_helpers(&mut self) {
        self.may_be_woken = true;
        self.has_helpers = true;
    }
}

/// A tool that has the model called on again later.
pub(crate) fn wakes(tool: &str) -> bool {
    const WAKING: [&str; 7] = [
        "invoke_subagent",
        "manage_subagents",
        "send_message",
        "schedule",
        "run_workflow",
        "swarm",
        "manage_task",
    ];
    WAKING.contains(&tool)
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    fn heard(turn: &mut Attempts, step: u64, asked: Option<u64>) -> (Step, Option<Count>) {
        let name = format!("step-{step}");
        let said = turn.said(&name, true);
        assert_eq!(turn.said(&name, true), Step::Same);
        (said, asked.map(|asked| turn.counted(asked)))
    }

    #[test]
    fn an_answer_said_again_and_again_is_stopped_at_the_fourth() {
        let mut turn = Attempts::default();
        let heard = [(1, 700), (3, 1400), (5, 2100), (7, 2800)]
            .map(|(step, asked)| heard(&mut turn, step, Some(asked)));
        assert_eq!(heard[0], (Step::New, Some(Count::Fine)));
        assert_eq!(heard[1], (Step::Again, Some(Count::Attempt)));
        assert_eq!(heard[2], (Step::Again, Some(Count::Attempt)));
        assert_eq!(heard[3].0, Step::TooOften);
    }

    #[test]
    fn so_is_one_that_is_not_even_counted() {
        let mut turn = Attempts::default();
        let heard = [1, 3, 5, 7].map(|step| heard(&mut turn, step, None).0);
        let expected = [Step::New, Step::Again, Step::Again, Step::TooOften];
        assert_eq!(heard, expected);
        // One that is good at last takes the place of those that were not.
        let mut turn = Attempts::default();
        turn.said("step-1", true);
        assert_eq!(turn.said("step-3", true), Step::Again);
        assert_eq!(turn.counted(700), Count::Fine);
        assert!(!turn.worked(true));
    }

    #[test]
    fn a_model_that_a_hook_sends_on_says_one_thing_after_another() {
        let mut turn = Attempts::default();
        let mut asked = 700;
        assert_eq!(
            heard(&mut turn, 1, Some(asked)),
            (Step::New, Some(Count::Fine))
        );
        for step in 2..20 {
            asked += 700 + step * 30;
            let expected = match step {
                2 => (Step::Again, Some(Count::Another)),
                _ => (Step::New, Some(Count::Fine)),
            };
            assert_eq!(heard(&mut turn, step, Some(asked)), expected);
        }
        // And where its counts come late.
        let mut turn = Attempts::default();
        assert_eq!(heard(&mut turn, 1, None).0, Step::New);
        assert_eq!(
            heard(&mut turn, 3, Some(700)),
            (Step::Again, Some(Count::Fine))
        );
        assert_eq!(turn.counted(1500), Count::Another);
        assert_eq!(heard(&mut turn, 5, None).0, Step::New);
        assert_eq!(heard(&mut turn, 7, None).0, Step::New);
    }

    #[test]
    fn an_attempt_without_a_proof_goes_for_an_answer() {
        let mut turn = Attempts::default();
        heard(&mut turn, 1, Some(700));
        assert_eq!(heard(&mut turn, 3, None).0, Step::Again);
        assert!(turn.worked(false));
        assert!(!turn.worked(false));
    }

    #[test]
    fn work_between_two_answers_makes_them_two() {
        let mut turn = Attempts::default();
        for step in 1..9 {
            let expected = (Step::New, Some(Count::Fine));
            assert_eq!(heard(&mut turn, step, Some(step * 700)), expected);
            turn.worked(true);
        }
    }

    #[test]
    fn a_turn_that_may_be_woken_goes_by_what_was_not_counted() {
        let mut turn = Attempts::default();
        turn.may_be_woken();
        let mut asked = 0;
        for step in 1..9 {
            asked += 700 + step * 30;
            assert_eq!(heard(&mut turn, step, Some(asked)).0, Step::New);
        }
        let mut turn = Attempts::default();
        turn.may_be_woken();
        heard(&mut turn, 9, Some(700));
        assert_eq!(turn.said("step-11", true), Step::New);
        assert_eq!(turn.said("step-13", true), Step::Again);
        // Where none ever come they say nothing.
        assert_eq!(turn.said("step-15", false), Step::New);
    }

    /// The first of them stands there twice.
    #[test]
    fn it_is_stopped_at_the_fourth_attempt_too() {
        let mut turn = Attempts::default();
        turn.may_be_woken();
        let said = [1, 2, 3, 4].map(|step| heard(&mut turn, step, Some(step * 700)).0);
        assert_eq!(said, [Step::New, Step::New, Step::Again, Step::TooOften]);
    }

    #[test]
    fn answers_with_nothing_in_them_are_stopped() {
        let mut turn = Attempts::default();
        let stopped = (1..=20).find(|count| turn.counted(count * 700) == Count::TooMany);
        assert_eq!(stopped, Some(11));
        // A command in the background asks for nothing itself, and a subagent does.
        for (has_helpers, expected) in [(false, 11), (true, 41)] {
            let mut turn = Attempts::default();
            turn.may_be_woken();
            if has_helpers {
                turn.has_helpers();
            }
            let stopped = (1..=60).find(|count| turn.counted(count * 700) == Count::TooMany);
            assert_eq!(stopped, Some(expected));
        }
        let mut turn = Attempts::default();
        for count in 1..=20 {
            assert_eq!(turn.counted(count * 700), Count::Fine);
            turn.worked(true);
        }
    }
}
