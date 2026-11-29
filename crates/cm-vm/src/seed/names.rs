//! First names for the person a new account's Linux appears to belong to.
//!
//! A Linux user named after the Mac account puts the owner's name in every prompt, home path
//! and log of every account, and makes all of them look like one person's machines. New
//! accounts get a common English first name instead.

use super::hostname::fnv1a;

/// Common English given names. Each is already a valid Linux user name and none is a Debian
/// system user or group, so `useradd` never collides with the base image.
const NAMES: &[&str] = &[
    "aaron", "adam", "alice", "amanda", "amy", "andrew", "anna", "ashley", "ava", "ben", "brian",
    "caleb", "carol", "chloe", "chris", "claire", "daniel", "david", "diana", "dylan", "edward",
    "eli", "ella", "ellie", "emily", "emma", "eric", "ethan", "evan", "frank", "george", "grace",
    "hannah", "hazel", "helen", "henry", "holly", "ian", "irene", "isaac", "jack", "jacob",
    "james", "jason", "jenny", "jessica", "john", "jonah", "joseph", "julia", "justin", "karen",
    "kate", "katie", "kevin", "kyle", "laura", "leah", "liam", "lily", "linda", "lisa", "logan",
    "lucas", "lucy", "luke", "mark", "mary", "mason", "megan", "mia", "michael", "molly", "nancy",
    "natalie", "nathan", "noah", "nora", "oliver", "olivia", "owen", "paul", "peter", "rachel",
    "rebecca", "robert", "ruby", "ruth", "ryan", "samuel", "sarah", "scott", "sophia", "sophie",
    "stella", "steven", "susan", "thomas", "tyler", "victor", "violet", "wendy", "william",
];

/// A name chosen by `seed`, skipping `taken` regardless of case. When every name is taken the
/// chosen one gets a number, as people with a common name often do.
pub fn pick(seed: &[u8; 32], taken: &[String]) -> String {
    let is_taken = |name: &str| taken.iter().any(|used| used.eq_ignore_ascii_case(name));
    let start = (fnv1a(seed) % NAMES.len() as u64) as usize;
    for offset in 0..NAMES.len() {
        let name = NAMES[(start + offset) % NAMES.len()];
        if !is_taken(name) {
            return name.to_owned();
        }
    }
    let name = NAMES[start];
    (2..)
        .map(|number| format!("{name}{number}"))
        .find(|candidate| !is_taken(candidate))
        .unwrap_or_else(|| name.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_name_is_a_plain_unreserved_user_name() {
        for name in NAMES {
            assert_eq!(super::super::sanitize_user_name(name), *name);
            assert!(!super::super::RESERVED_USER_NAMES.contains(name), "{name}");
            assert!((2..=8).contains(&name.len()), "{name}");
        }
        let mut sorted = NAMES.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), NAMES.len());
    }

    #[test]
    fn the_seed_chooses_and_taken_names_are_skipped() {
        let first = pick(&[1; 32], &[]);
        assert_eq!(pick(&[1; 32], &[]), first);
        let seeds = (0..32u8).map(|byte| pick(&[byte; 32], &[]));
        assert!(seeds.collect::<std::collections::HashSet<_>>().len() > 8);
        let other = pick(&[1; 32], &[first.to_uppercase()]);
        assert_ne!(other, first);
    }

    #[test]
    fn a_number_is_added_once_every_name_is_used() {
        let mut taken: Vec<String> = NAMES.iter().map(|name| (*name).to_owned()).collect();
        let numbered = pick(&[3; 32], &taken);
        assert!(numbered.ends_with('2'), "{numbered}");
        taken.push(numbered.clone());
        let next = pick(&[3; 32], &taken);
        assert_ne!(next, numbered);
        assert!(next.ends_with('3'), "{next}");
    }
}
