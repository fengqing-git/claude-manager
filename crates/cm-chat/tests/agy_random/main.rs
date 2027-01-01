//! Made-up days with a made-up `agy`: the person writes, allows, denies, stops and takes back, the
//! program talks, works, fails, says things late and goes away in the midst of it all. Whatever
//! happens, nothing said is lost or doubled, and no conversation stays busy for ever.

#[path = "../agy_support/mod.rs"]
mod agy_support;
mod day;
#[path = "../conversation_random_box/dice.rs"]
mod dice;

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::panic::{AssertUnwindSafe, catch_unwind, set_hook};

use day::Day;

const DAYS: u64 = 1_000;

thread_local! {
    /// What went wrong last, and where.
    static WHY: RefCell<String> = const { RefCell::new(String::new()) };
}

/// What it was, without the names and numbers of the day.
fn kind_of(why: &str) -> String {
    why.lines()
        .take(2)
        .map(|line| &line[..line.floor_char_boundary(70)])
        .collect()
}

/// Lives them all, and tells of the shortest of each kind that went wrong.
fn live(from: u64) {
    set_hook(Box::new(|why| WHY.set(why.to_string())));
    let mut wrong: Vec<(String, String)> = Vec::new();
    let mut late = 0;
    for seed in from..from + DAYS {
        let mut day = Day::new(seed);
        if catch_unwind(AssertUnwindSafe(|| day.live())).is_err() {
            wrong.push((day.log(), WHY.take()));
        }
        late += day.late();
    }
    wrong.sort_by_key(|(log, _)| log.len());
    let mut told = BTreeSet::new();
    for (log, why) in &wrong {
        if told.insert(kind_of(why)) {
            println!("{} days went wrong, one so:\n{why}\n\n{log}\n", wrong.len());
        }
    }
    println!("{late} of the app's own were turned down late");
    assert!(late > 0, "nothing is turned down late");
    assert!(wrong.is_empty());
}

#[test]
fn a_thousand_days() {
    live(0);
}

#[test]
fn a_thousand_more() {
    live(1_000_000);
}

#[test]
fn a_third_thousand() {
    live(2_000_000);
}

#[test]
fn a_fourth_thousand() {
    live(3_000_000);
}
