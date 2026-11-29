//! How the main account and the app name a task: its id (`t7k2a`), its number (`T-0012`,
//! `t-12`, `12`), or in a call that creates several, its place in that call (`#2`).

use super::super::board::Board;
use super::super::naming;
use super::super::roles::place::QueueKey;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::team) enum Reference<'a> {
    Id(&'a str),
    Number(u32),
    /// 1-based, among the tasks of the same call.
    Position(usize),
}

pub(in crate::team) fn parse(text: &str) -> Option<Reference<'_>> {
    let text = text.trim();
    if naming::is_job_id(text) {
        return Some(Reference::Id(text));
    }
    if let Some(position) = text.strip_prefix('#') {
        return digits(position)
            .and_then(|position| usize::try_from(position).ok())
            .filter(|position| *position >= 1)
            .map(Reference::Position);
    }
    let number = text
        .strip_prefix("T-")
        .or_else(|| text.strip_prefix("t-"))
        .unwrap_or(text);
    digits(number)
        .filter(|number| *number >= 1)
        .map(Reference::Number)
}

fn digits(text: &str) -> Option<u32> {
    if text.is_empty() || text.len() > 9 || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

impl Board {
    /// The id of the task of `queue` (a main account's own, or a team's) that `text` names by
    /// id or number; other queues' tasks do not exist for it.
    pub(in crate::team) fn resolve(&self, queue: &QueueKey, text: &str) -> Option<String> {
        match parse(text)? {
            Reference::Id(id) => self
                .get(id)
                .filter(|entry| queue.holds(&entry.job))
                .map(|entry| entry.job.id.clone()),
            Reference::Number(number) => self
                .entries()
                .find(|entry| queue.holds(&entry.job) && entry.job.number == number)
                .map(|entry| entry.job.id.clone()),
            Reference::Position(_) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tasks_are_named_by_id_number_or_place() {
        assert_eq!(parse("t7k2a"), Some(Reference::Id("t7k2a")));
        assert_eq!(parse("T-0012"), Some(Reference::Number(12)));
        assert_eq!(parse(" t-12 "), Some(Reference::Number(12)));
        assert_eq!(parse("12"), Some(Reference::Number(12)));
        assert_eq!(parse("#2"), Some(Reference::Position(2)));
        for bad in [
            "",
            "#0",
            "T-0",
            "T-",
            "T-12a",
            "#",
            "t7k2",
            "1234567890",
            "-3",
        ] {
            assert_eq!(parse(bad), None, "{bad}");
        }
    }
}
