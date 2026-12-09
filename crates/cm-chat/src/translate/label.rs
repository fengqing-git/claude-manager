//! The words an answer is told back with. The bridge echoes an `answer`'s `label` in its
//! `answered` line, and that line is all a conversation rebuilt from the bridge's log learns of
//! an answer it did not take itself. So the daemon labels its own answers with themselves, in
//! the contract's JSON, and reads them back whole; any other label is only words.

use cm_chat_proto::{CardAnswer, CardAsk, PermissionDecision, PlanDecision};

use crate::wire::Decision;
use crate::wire::values::utf16_len;

/// `MAX_ANSWER_LABEL` in the bridge, which keeps no more.
const MAX_LABEL_UNITS: usize = 2000;

/// The answer without the person's own words, for a label the whole would make too long.
fn without_words(answer: &CardAnswer) -> CardAnswer {
    let mut answer = answer.clone();
    match &mut answer {
        CardAnswer::Permission { note, .. } => *note = None,
        CardAnswer::Question { answers, .. } => {
            for given in answers {
                given.other = None;
            }
        }
        CardAnswer::Plan {
            decision: PlanDecision::KeepPlanning { note },
        } => note.clear(),
        _ => {}
    }
    answer
}

/// The label for an answer the daemon gives: the answer itself, else without the person's own
/// words, within what the bridge keeps; none when even that is too long.
pub fn answer_label(answer: &CardAnswer) -> Option<String> {
    if !matches!(
        answer,
        CardAnswer::Permission { .. } | CardAnswer::Question { .. } | CardAnswer::Plan { .. }
    ) {
        return None;
    }
    [answer.clone(), without_words(answer)]
        .iter()
        .find_map(|answer| {
            let text = serde_json::to_string(answer).ok()?;
            (utf16_len(&text) <= MAX_LABEL_UNITS).then_some(text)
        })
}

/// The words of a label that is not one of the daemon's: what a viewer shows of an answer it
/// knows nothing else of. One of the daemon's that does not fit its card says nothing.
pub fn label_words(label: &str) -> Option<&str> {
    serde_json::from_str::<CardAnswer>(label)
        .is_err()
        .then_some(label)
}

/// The answer a label holds, when it is one of the daemon's for this card and agrees with the
/// decision the bridge says it took.
pub fn answer_from_label(ask: &CardAsk, decision: Decision, label: &str) -> Option<CardAnswer> {
    let answer: CardAnswer = serde_json::from_str(label).ok()?;
    let is_deny = decision == Decision::Deny;
    let fits = match (ask, &answer) {
        (
            CardAsk::Permission { .. },
            CardAnswer::Permission {
                decision: given, ..
            },
        ) => {
            matches!(
                (decision, given),
                (Decision::Allow, PermissionDecision::Allow)
                    | (Decision::AllowSession, PermissionDecision::AllowSession)
                    | (Decision::Deny, PermissionDecision::Deny)
            )
        }
        (
            CardAsk::Question { .. },
            CardAnswer::Question {
                answers,
                is_skipped,
            },
        ) => {
            decision != Decision::Terminal
                && *is_skipped == is_deny
                && answers.is_empty() == is_deny
        }
        (CardAsk::SubSession { .. }, CardAnswer::SubSession { is_started }) => {
            *is_started == (decision == Decision::Allow)
        }
        (CardAsk::PlanReview { .. }, CardAnswer::Plan { decision: given }) => match given {
            PlanDecision::Approve { .. } => decision == Decision::Allow,
            PlanDecision::KeepPlanning { .. } => is_deny,
            PlanDecision::Unknown => false,
        },
        _ => false,
    };
    fits.then_some(answer)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cm_chat_proto::{PermissionModeId, QuestionAnswer};

    fn question(other: &str) -> CardAnswer {
        CardAnswer::Question {
            answers: vec![QuestionAnswer {
                labels: vec!["Yes".to_owned()],
                other: Some(other.to_owned()),
            }],
            is_skipped: false,
        }
    }

    #[test]
    fn labels_an_answer_with_itself_and_drops_the_persons_words_when_too_long() {
        let short = question("as I said");
        let label = answer_label(&short).expect("a label");
        let ask = CardAsk::Question {
            questions: Vec::new(),
        };
        assert_eq!(
            answer_from_label(&ask, Decision::Allow, &label),
            Some(short)
        );
        let long = question(&"x".repeat(2000));
        let label = answer_label(&long).expect("a shorter label");
        assert_eq!(
            answer_from_label(&ask, Decision::Allow, &label),
            Some(without_words(&long))
        );
        let longest = CardAnswer::Question {
            answers: vec![QuestionAnswer {
                labels: vec!["y".repeat(2000)],
                other: None,
            }],
            is_skipped: false,
        };
        assert_eq!(answer_label(&longest), None);
    }

    #[test]
    fn takes_back_only_an_answer_that_fits_the_card_and_the_decision() {
        let plan = CardAsk::PlanReview {
            plan: String::new(),
            plan_total: None,
            then: Vec::new(),
        };
        let approved = CardAnswer::Plan {
            decision: PlanDecision::Approve {
                then: PermissionModeId::Auto,
            },
        };
        let label = answer_label(&approved).expect("a label");
        assert_eq!(
            answer_from_label(&plan, Decision::Allow, &label),
            Some(approved)
        );
        assert_eq!(answer_from_label(&plan, Decision::Deny, &label), None);
        let question = CardAsk::Question {
            questions: Vec::new(),
        };
        assert_eq!(answer_from_label(&question, Decision::Allow, &label), None);
        assert_eq!(answer_from_label(&plan, Decision::Allow, "Approved"), None);
        let skipped = CardAnswer::Question {
            answers: Vec::new(),
            is_skipped: true,
        };
        let label = answer_label(&skipped).expect("a label");
        assert_eq!(
            answer_from_label(&question, Decision::Deny, &label),
            Some(skipped)
        );
        assert_eq!(answer_from_label(&question, Decision::Allow, &label), None);
    }
}
