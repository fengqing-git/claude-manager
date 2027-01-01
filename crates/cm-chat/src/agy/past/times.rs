//! When each step of a conversation was, as `agy`'s own record of it has them. `session/load`
//! tells no time and gives a message of the person's no number: which step it is shows by those of
//! the model's around it.

use std::collections::BTreeMap;

use cm_chat_proto::Timestamp;

/// Of as many steps as anybody knows it of.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AgyTimes {
    all: BTreeMap<u64, Timestamp>,
    /// What the person said.
    persons: BTreeMap<u64, Timestamp>,
}

impl AgyTimes {
    pub fn note(&mut self, step: u64, at: Timestamp, is_persons: bool) {
        self.all.insert(step, at);
        if is_persons {
            self.persons.insert(step, at);
        }
    }

    pub(super) fn of_step(&self, step: u64) -> Option<Timestamp> {
        self.all.get(&step).copied()
    }

    /// When each message was sent. `told` has `None` for a message and its number for a step of the
    /// model's, in the order they were told in.
    pub(super) fn of_messages(&self, told: &[Option<u64>]) -> Vec<Option<Timestamp>> {
        let runs: Vec<&[Option<u64>]> = told
            .chunk_by(|one, next| one.is_none() == next.is_none())
            .collect();
        let mut found = Vec::new();
        let mut from = 0;
        for (at, run) in runs.iter().enumerate() {
            if let Some(last) = run.iter().flatten().max() {
                from = last.saturating_add(1);
                continue;
            }
            let next = runs.get(at + 1);
            let until = next.and_then(|next| next.iter().flatten().min().copied());
            let between: Vec<Timestamp> = self
                .persons
                .range(from..until.unwrap_or(u64::MAX).max(from))
                .map(|(_, at)| *at)
                .collect();
            // Pictures alone are a step, and nobody is told of them.
            let untold = between.len().saturating_sub(run.len());
            found.extend((0..run.len()).map(|message| between.get(untold + message).copied()));
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    fn at(second: i64) -> Timestamp {
        Timestamp::from_second(second).expect("a time")
    }

    /// The person's steps end in `p`.
    fn times(steps: &str) -> AgyTimes {
        let mut times = AgyTimes::default();
        for step in steps.split_whitespace() {
            let number = step.trim_end_matches('p').parse().expect("a number");
            let second = i64::try_from(number).expect("a small one") + 100;
            times.note(number, at(second), step.ends_with('p'));
        }
        times
    }

    #[test]
    fn a_message_has_the_time_of_the_step_between_its_neighbours() {
        let known = times("0p 1 2p 3 4 5p 6");
        let told = [None, Some(1), None, Some(3), Some(4), None, Some(6)];
        let found = known.of_messages(&told);
        assert_eq!(found, [Some(at(100)), Some(at(102)), Some(at(105))]);
        assert_eq!(known.of_step(4), Some(at(104)));
        // The second one had no answer.
        let known = times("0p 1 2p 3p 4");
        let found = known.of_messages(&[None, Some(1), None, None, Some(4)]);
        assert_eq!(found, [Some(at(100)), Some(at(102)), Some(at(103))]);
    }

    #[test]
    fn what_nobody_knows_is_left_open() {
        let told = [None, Some(1), None, Some(3), None];
        assert_eq!(AgyTimes::default().of_messages(&told), [None, None, None]);
        // A fork has only what came after it was made.
        let found = times("4p 5").of_messages(&told);
        assert_eq!(found, [None, None, Some(at(104))]);
        // The first of these was a picture alone.
        let found = times("0p 1 2p 3p 4").of_messages(&[None, Some(1), None, Some(4)]);
        assert_eq!(found, [Some(at(100)), Some(at(103))]);
        // Nor does a record that counts otherwise end in a panic.
        let found = times("9p").of_messages(&[Some(u64::MAX), None, Some(1), None]);
        assert_eq!(found, [None, Some(at(109))]);
    }
}
