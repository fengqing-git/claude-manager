//! Reading what `git diff` prints: the changed files (`--name-status -z` with `--numstat -z`) and
//! one file's hunks. It is untrusted: what does not read as expected is left out.

use std::collections::{HashMap, HashSet};

use cm_proto::{
    CrewDiffFile, CrewDiffHunk, CrewDiffStatus, MAX_CREW_DIFF_LINE_CHARS, MAX_CREW_DIFF_LINES,
};

/// One file's hunks.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Hunks {
    pub(super) hunks: Vec<CrewDiffHunk>,
    pub(super) is_binary: bool,
    pub(super) is_cut: bool,
}

/// The records of `-z` output; one that was cut off is left out.
fn records(output: &str) -> impl Iterator<Item = &str> {
    output
        .rfind('\0')
        .map(|end| &output[..end])
        .into_iter()
        .flat_map(|whole| whole.split('\0'))
}

/// Added and removed lines, and whether it is binary.
type Counts = (Option<u32>, Option<u32>, bool);

fn counts(numstat: &str) -> HashMap<&str, Counts> {
    let mut found = HashMap::new();
    let mut records = records(numstat);
    while let Some(record) = records.next() {
        let mut parts = record.splitn(3, '\t');
        let (Some(added), Some(removed), Some(path)) = (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        // A rename: what it was and what it is follow.
        let path = if path.is_empty() {
            let (Some(_), Some(new)) = (records.next(), records.next()) else {
                break;
            };
            new
        } else {
            path
        };
        let is_binary = added == "-" && removed == "-";
        found.insert(path, (added.parse().ok(), removed.parse().ok(), is_binary));
    }
    found
}

/// The changed files, in git's order.
pub(super) fn files(name_status: &str, numstat: &str) -> Vec<CrewDiffFile> {
    let counts = counts(numstat);
    let mut files = Vec::new();
    let mut seen = HashSet::new();
    let mut records = records(name_status);
    while let Some(status) = records.next() {
        let status = match status.chars().next() {
            Some('A') => CrewDiffStatus::Added,
            Some('D') => CrewDiffStatus::Deleted,
            Some('R') => CrewDiffStatus::Renamed,
            Some('C') => CrewDiffStatus::Copied,
            Some('T') => CrewDiffStatus::TypeChanged,
            Some(_) => CrewDiffStatus::Modified,
            None => continue,
        };
        let from = if matches!(status, CrewDiffStatus::Renamed | CrewDiffStatus::Copied) {
            let Some(from) = records.next() else { break };
            Some(from.to_owned())
        } else {
            None
        };
        let Some(path) = records.next() else { break };
        if !seen.insert(path) {
            continue;
        }
        let (added, removed, is_binary) = counts.get(path).copied().unwrap_or_default();
        files.push(CrewDiffFile {
            path: path.to_owned(),
            from,
            status,
            added,
            removed,
            is_binary,
        });
    }
    files
}

/// `-<start>[,<lines>] +<start>[,<lines>] @@…`.
fn numbers(header: &str) -> Option<CrewDiffHunk> {
    let mut parts = header.split(' ');
    let old = parts.next()?.strip_prefix('-')?;
    let new = parts.next()?.strip_prefix('+')?;
    parts.next()?.starts_with("@@").then_some(())?;
    let range = |text: &str| -> Option<(u32, u32)> {
        let (start, lines) = text.split_once(',').unwrap_or((text, "1"));
        Some((start.parse().ok()?, lines.parse().ok()?))
    };
    let (old_start, old_lines) = range(old)?;
    let (new_start, new_lines) = range(new)?;
    Some(CrewDiffHunk {
        old_start,
        old_lines,
        new_start,
        new_lines,
        lines: Vec::new(),
    })
}

/// The hunks in `diff`, the diff of one file with `a/` and `b/` prefixes. `from`: what it was
/// renamed or copied from, whose own changes are left out. `is_output_cut`: git printed more
/// than was kept.
pub(super) fn hunks(diff: &str, from: Option<&str>, is_output_cut: bool) -> Hunks {
    let skipped = from.map(|from| format!("diff --git a/{from} b/{from}"));
    let mut parsed = Hunks {
        is_cut: is_output_cut,
        ..Hunks::default()
    };
    let mut room = MAX_CREW_DIFF_LINES;
    let (mut is_skipping, mut is_in_hunk) = (false, false);
    let mut lines = diff.split_terminator('\n').peekable();
    while let Some(line) = lines.next() {
        // The last line of a cut output is not whole.
        if is_output_cut && lines.peek().is_none() {
            break;
        }
        if line.starts_with("diff --git ") {
            is_skipping = skipped.as_deref() == Some(line);
            is_in_hunk = false;
            continue;
        }
        if is_skipping {
            continue;
        }
        if let Some(header) = line.strip_prefix("@@ ") {
            let hunk = numbers(header);
            is_in_hunk = hunk.is_some();
            parsed.hunks.extend(hunk);
            continue;
        }
        if !is_in_hunk {
            if line.starts_with("Binary files ") || line == "GIT binary patch" {
                parsed.is_binary = true;
            }
            continue;
        }
        // `diff.suppressBlankEmpty` leaves out the space of an empty line of context.
        let line = if line.is_empty() { " " } else { line };
        if !line.starts_with([' ', '+', '-', '\\']) {
            is_in_hunk = false;
            continue;
        }
        if room == 0 {
            parsed.is_cut = true;
            break;
        }
        room -= 1;
        let kept: String = line.chars().take(MAX_CREW_DIFF_LINE_CHARS).collect();
        parsed.is_cut |= kept.len() < line.len();
        if let Some(hunk) = parsed.hunks.last_mut() {
            hunk.lines.push(kept);
        }
    }
    parsed
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn files_have_their_status_and_counts() {
        let names = "A\0new file.txt\0R097\0old.rs\0src/new.rs\0M\0b.png\0D\0gone\0T\0link\0";
        let numstat =
            "3\t0\tnew file.txt\x001\t1\t\0old.rs\0src/new.rs\0-\t-\tb.png\x000\t4\tgone\0";
        let files = files(names, numstat);
        let shown: Vec<_> = files
            .iter()
            .map(|file| (file.path.as_str(), file.status, file.added, file.is_binary))
            .collect();
        assert_eq!(
            shown,
            [
                ("new file.txt", CrewDiffStatus::Added, Some(3), false),
                ("src/new.rs", CrewDiffStatus::Renamed, Some(1), false),
                ("b.png", CrewDiffStatus::Modified, None, true),
                ("gone", CrewDiffStatus::Deleted, Some(0), false),
                ("link", CrewDiffStatus::TypeChanged, None, false),
            ]
        );
        assert_eq!(files[1].from.as_deref(), Some("old.rs"));
        assert_eq!(files[3].removed, Some(4));
    }

    #[test]
    fn what_was_cut_off_is_left_out() {
        assert_eq!(files("M\0a\0M\0half", "1\t1\ta\0").len(), 1);
        assert_eq!(files("", ""), []);
        assert_eq!(files("R100\0from\0", ""), []);
    }

    #[test]
    fn hunks_are_read_as_git_numbers_them() {
        let diff = "diff --git a/a b/a\nindex 1..2 100644\n--- a/a\n+++ b/a\n@@ -1,3 +1,4 @@ fn x\n one\n-two\n+2\n+3\n\n@@ -9 +10 @@\n-x\n+y\n\\ No newline at end of file\n";
        let parsed = hunks(diff, None, false);
        assert!(!parsed.is_cut && !parsed.is_binary);
        let [first, second] = &parsed.hunks[..] else {
            panic!("{parsed:?}");
        };
        assert_eq!(
            (first.old_start, first.old_lines, first.new_lines),
            (1, 3, 4)
        );
        assert_eq!(first.lines, [" one", "-two", "+2", "+3", " "]);
        assert_eq!((second.old_start, second.new_start), (9, 10));
        assert_eq!(second.lines.len(), 3);
    }

    #[test]
    fn what_a_renamed_file_was_has_no_hunks_of_its_own_here() {
        let diff = "diff --git a/old b/old\n@@ -1 +1 @@\n-a\n+b\ndiff --git a/old b/copy\ncopy from old\ncopy to copy\n@@ -2 +2 @@\n-c\n+d\n";
        let parsed = hunks(diff, Some("old"), false);
        assert_eq!(parsed.hunks.len(), 1);
        assert_eq!(parsed.hunks[0].lines, ["-c", "+d"]);
    }

    #[test]
    fn binary_files_and_the_limits_are_said() {
        let binary = "diff --git a/b b/b\nBinary files a/b and b/b differ\n";
        assert!(hunks(binary, None, false).is_binary);
        let long = format!("@@ -1 +1 @@\n+{}\n", "x".repeat(MAX_CREW_DIFF_LINE_CHARS));
        let parsed = hunks(&long, None, false);
        assert!(parsed.is_cut);
        assert_eq!(parsed.hunks[0].lines[0].len(), MAX_CREW_DIFF_LINE_CHARS);
        let many = format!("@@ -1 +1 @@\n{}", "+x\n".repeat(MAX_CREW_DIFF_LINES + 3));
        let parsed = hunks(&many, None, false);
        assert!(parsed.is_cut);
        assert_eq!(parsed.hunks[0].lines.len(), MAX_CREW_DIFF_LINES);
        let cut = hunks("@@ -1 +1 @@\n+whole\n+hal", None, true);
        assert_eq!(cut.hunks[0].lines, ["+whole"]);
        assert!(cut.is_cut);
    }
}
