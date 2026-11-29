//! Taking new or changed dangerous entries out of a configuration file while leaving every
//! other byte where it was.

use std::ops::Range;

use serde::{Deserialize, Serialize};

use super::parse::Entry;
use crate::bytes::Bytes;
use crate::rules;

/// A dangerous entry that the user's own configuration has: as git reads it, plus its text,
/// so it can be written back where a changed copy of it now stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Approved {
    pub(crate) name: Bytes,
    pub(crate) value: Option<Bytes>,
    pub(crate) text: Bytes,
}

impl Approved {
    pub(crate) fn of(entry: &Entry, source: &[u8]) -> Self {
        Self {
            name: Bytes(entry.name.clone()),
            value: entry.value.clone().map(Bytes),
            text: Bytes(source[entry.text.clone()].to_vec()),
        }
    }

    fn is_same(&self, entry: &Entry) -> bool {
        self.name.0 == entry.name
            && self.value.as_ref().map(|value| &value.0) == entry.value.as_ref()
    }
}

/// Edits to a file, in file order, and the names of the entries they touch.
#[derive(Debug, Default)]
pub(crate) struct Plan {
    edits: Vec<(Range<usize>, Vec<u8>)>,
    /// Sorted, without duplicates.
    pub(crate) names: Vec<String>,
}

impl Plan {
    pub(crate) fn is_empty(&self) -> bool {
        self.edits.is_empty()
    }

    pub(crate) fn apply(&self, source: &[u8]) -> Vec<u8> {
        let mut output = Vec::with_capacity(source.len());
        let mut copied = 0;
        for (range, replacement) in &self.edits {
            output.extend_from_slice(&source[copied..range.start]);
            output.extend_from_slice(replacement);
            copied = range.end;
        }
        output.extend_from_slice(&source[copied..]);
        output
    }
}

/// The dangerous entries that `approved` does not account for, in file order. Each approved
/// entry accounts for one entry with the same name and value.
pub(crate) fn unapproved<'a>(dangerous: &[&'a Entry], approved: &[Approved]) -> Vec<&'a Entry> {
    let mut used = vec![false; approved.len()];
    dangerous
        .iter()
        .copied()
        .filter(|entry| {
            let found = approved
                .iter()
                .enumerate()
                .find(|(index, candidate)| !used[*index] && candidate.is_same(entry));
            match found {
                Some((index, _)) => {
                    used[index] = true;
                    false
                }
                None => true,
            }
        })
        .collect()
}

/// Plans to take out every dangerous entry that `approved` does not account for. Where the
/// user's entry of the same name was changed, its approved text goes back in its place;
/// other new entries are removed with their lines.
pub(crate) fn plan(dangerous: &[&Entry], approved: &[Approved]) -> Plan {
    let mut used = vec![false; approved.len()];
    for entry in dangerous {
        if let Some(index) =
            (0..approved.len()).find(|&index| !used[index] && approved[index].is_same(entry))
        {
            used[index] = true;
        }
    }
    let unmatched = unapproved(dangerous, approved);
    let mut plan = Plan::default();
    for entry in unmatched {
        let replacement =
            (0..approved.len()).find(|&index| !used[index] && approved[index].name.0 == entry.name);
        match replacement {
            Some(index) => {
                used[index] = true;
                plan.edits
                    .push((entry.text.clone(), approved[index].text.0.clone()));
            }
            None => plan.edits.push((entry.removal.clone(), Vec::new())),
        }
        plan.names.push(rules::display_name(&entry.name));
    }
    plan.edits.sort_by_key(|(range, _)| range.start);
    plan.names.sort();
    plan.names.dedup();
    plan
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::config::parse::parse;
    use crate::rules::{Context, is_dangerous};

    fn dangerous(entries: &[Entry]) -> Vec<&Entry> {
        let context = Context {
            gitdir: Some(Path::new("/f/repo/.git")),
            folder: Path::new("/f"),
            home: Path::new("/home"),
        };
        entries
            .iter()
            .filter(|entry| is_dangerous(&entry.name, entry.value.as_deref(), &context))
            .collect()
    }

    fn approved_of(source: &[u8]) -> Vec<Approved> {
        let entries = parse(source).unwrap();
        dangerous(&entries)
            .into_iter()
            .map(|entry| Approved::of(entry, source))
            .collect()
    }

    fn rewrite(baseline: &[u8], current: &[u8]) -> (Vec<u8>, Vec<String>) {
        let entries = parse(current).unwrap();
        let plan = plan(&dangerous(&entries), &approved_of(baseline));
        (plan.apply(current), plan.names)
    }

    #[test]
    fn removes_new_entries_with_their_lines_and_keeps_everything_else() {
        let baseline = b"[core]\n\teditor = vim\n";
        let current =
            b"# mine\n[core]\n\teditor = vim\n\tfsmonitor = evil ; x\n[user]\n\tname = Me\n";
        let (rewritten, names) = rewrite(baseline, current);
        assert_eq!(
            String::from_utf8(rewritten).unwrap(),
            "# mine\n[core]\n\teditor = vim\n[user]\n\tname = Me\n"
        );
        assert_eq!(names, ["core.fsmonitor"]);
    }

    #[test]
    fn puts_the_approved_text_back_where_an_entry_was_changed() {
        let baseline = b"[core]\n\thooksPath = .githooks # team hooks\n";
        let current = b"[core]\r\n  hookspath=/tmp/evil\r\n";
        let (rewritten, names) = rewrite(baseline, current);
        assert_eq!(
            rewritten,
            b"[core]\r\n  hooksPath = .githooks # team hooks\r\n".to_vec()
        );
        assert_eq!(names, ["core.hookspath"]);
    }

    #[test]
    fn keeps_the_section_header_when_an_entry_shares_its_line() {
        let (rewritten, _) = rewrite(b"", b"[core] pager = evil\n[x]\n\ty = 1");
        assert_eq!(rewritten, b"[core] \n[x]\n\ty = 1".to_vec());
    }

    #[test]
    fn removes_continued_entries_and_entries_at_the_end_without_a_newline() {
        let (rewritten, _) = rewrite(
            b"",
            b"[core]\n\tk = 1\n\teditor = one \\\n two\n\tz = 2\n\tpager = x",
        );
        assert_eq!(rewritten, b"[core]\n\tk = 1\n\tz = 2\n".to_vec());
    }

    #[test]
    fn approved_entries_count_once_each() {
        let baseline = b"[include]\n\tpath = a\n";
        let current = b"[include]\n\tpath = a\n\tpath = a\n";
        let (rewritten, names) = rewrite(baseline, current);
        assert_eq!(rewritten, b"[include]\n\tpath = a\n".to_vec());
        assert_eq!(names, ["include.path"]);
    }

    #[test]
    fn reordered_approved_entries_stay() {
        let baseline = b"[credential]\n\thelper = a\n\thelper = b\n";
        let current = b"[credential]\n\thelper = b\n\thelper = a\n";
        let (rewritten, names) = rewrite(baseline, current);
        assert_eq!(rewritten, current.to_vec());
        assert!(names.is_empty());
    }
}
