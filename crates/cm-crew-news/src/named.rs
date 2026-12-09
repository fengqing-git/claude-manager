//! Who and how many a line of news names: an account and its members, a model family of it, a
//! list of task ids (`whose`, `resting`, `namedCount` of `newsLines.ts`).

use std::sync::LazyLock;

use regex::Regex;

use crate::js::{at, pattern};
use crate::said::Rest;

static WHOSE: LazyLock<Regex> = LazyLock::new(|| pattern(r"^(.+) \(([^()]*)\)$"));
static FAMILY: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"^(.+) on its (.+) models \(([^()]*)\)$"));
static MORE: LazyLock<Regex> = LazyLock::new(|| pattern(r" and (\d+) more$"));

const OTHERS: &str = "; its cards on other models keep working: ";

fn names(list: &str) -> Vec<String> {
    list.split(", ")
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .collect()
}

/// An account and the members on it: `Work (前端, 後端)`.
pub(crate) fn whose(named: &str) -> (String, Vec<String>) {
    match WHOSE.captures(named) {
        Some(found) => (at(&found, 1).into(), names(at(&found, 2))),
        None => (named.into(), Vec::new()),
    }
}

/// Who is at a limit: `Work (前端, 後端)`, or a model family of it, with its cards that go on:
/// `Work on its Claude/GPT models (前端; its cards on other models keep working: 審查)`.
pub(crate) fn resting(named: &str) -> Rest {
    let Some(found) = FAMILY.captures(named) else {
        let (worker, members) = whose(named);
        return Rest {
            worker,
            members,
            family: None,
            others: None,
            count: 0,
        };
    };
    let mut cards = at(&found, 3).split(OTHERS);
    Rest {
        worker: at(&found, 1).into(),
        members: names(cards.next().unwrap_or_default()),
        family: Some(at(&found, 2).into()),
        others: cards.next().map(names),
        count: 0,
    }
}

/// How many tasks a list of ids names: `t00001, t00002 and 3 more`; none past `u32`.
pub(crate) fn named_count(list: &str) -> Option<u32> {
    let (ids, more) = match MORE.captures(list) {
        Some(found) => {
            let start = found.get(0).map_or(list.len(), |whole| whole.start());
            let ids = list.get(..start).unwrap_or(list);
            (ids, at(&found, 1).parse::<u32>().ok()?)
        }
        None => (list, 0),
    };
    let listed = ids.split(", ").filter(|id| !id.is_empty()).count();
    u32::try_from(listed).ok()?.checked_add(more)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_the_tasks_a_list_names() {
        assert_eq!(named_count("t00001"), Some(1));
        assert_eq!(named_count("t00001, t00002"), Some(2));
        assert_eq!(named_count("t00001, t00002 and 38 more"), Some(40));
        assert_eq!(named_count(""), Some(0));
        assert_eq!(named_count("t00001 and 99999999999 more"), None);
        assert_eq!(named_count("t00001 and 4294967295 more"), None);
    }
}
