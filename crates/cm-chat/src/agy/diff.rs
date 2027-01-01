//! What changed in a file, line by line, from the whole of it before and after: that is all `agy`
//! says of a change.

use cm_chat_proto::PatchHunk;
use cm_chat_proto::limits::cut_chars;

/// Lines shown around a change.
const CONTEXT: usize = 3;
/// What an item holds of a change, as the bridge's plugin bounds Claude's.
const MAX_HUNKS: usize = 40;
const MAX_LINES: usize = 2000;
const MAX_LINE_CHARS: usize = 1000;
const MAX_CHARS: usize = 200_000;
/// Between two versions further apart than this nobody looks for what they have in common.
const MAX_STEPS: usize = 600;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Diff {
    pub(crate) hunks: Vec<PatchHunk>,
    /// Lines added and removed, those `hunks` leaves out included.
    pub(crate) added: u32,
    pub(crate) removed: u32,
    /// Lines `hunks` leaves out to stay within what an item may hold.
    pub(crate) cut_lines: u32,
}

impl Diff {
    pub(crate) fn bytes(&self) -> usize {
        let lines = self.hunks.iter().flat_map(|hunk| &hunk.lines);
        lines.map(|line| line.len() + 24).sum()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mark {
    Same,
    Gone,
    New,
}

#[derive(Debug, Clone, Copy)]
struct Line<'a> {
    mark: Mark,
    text: &'a str,
}

pub(crate) fn between(old: &str, new: &str) -> Diff {
    let (old, new) = (lines_of(old), lines_of(new));
    let script = script(&old, &new);
    let count = |mark| script.iter().filter(|line| line.mark == mark).count();
    let mut diff = Diff {
        added: saturate(count(Mark::New)),
        removed: saturate(count(Mark::Gone)),
        ..Diff::default()
    };
    let (mut lines, mut chars) = (0, 0);
    for (hunk, count) in hunks(&script) {
        let size: usize = hunk.lines.iter().map(|line| line.chars().count()).sum();
        let is_kept =
            diff.hunks.len() < MAX_HUNKS && lines + count <= MAX_LINES && chars + size <= MAX_CHARS;
        if is_kept {
            (lines, chars) = (lines + count, chars + size);
            diff.hunks.push(hunk);
        } else {
            diff.cut_lines = diff.cut_lines.saturating_add(saturate(count));
        }
    }
    diff
}

fn lines_of(text: &str) -> Vec<&str> {
    text.split_terminator('\n').collect()
}

fn saturate(count: usize) -> u32 {
    u32::try_from(count).unwrap_or(u32::MAX)
}

/// Every line of both, in order.
fn script<'a>(old: &[&'a str], new: &[&'a str]) -> Vec<Line<'a>> {
    let of = |mark| move |text: &&'a str| Line { mark, text };
    let start = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let (old_rest, new_rest) = (&old[start..], &new[start..]);
    let ends = old_rest.iter().rev().zip(new_rest.iter().rev());
    let end = ends.take_while(|(a, b)| a == b).count();
    let (old_end, new_end) = (old.len() - end, new.len() - end);
    let mut lines: Vec<Line<'a>> = old[..start].iter().map(of(Mark::Same)).collect();
    lines.extend(shortest(&old[start..old_end], &new[start..new_end]));
    lines.extend(old[old_end..].iter().map(of(Mark::Same)));
    lines
}

/// How far into `old` the furthest way comes on each diagonal, one entry per step taken before.
type Reach = Vec<usize>;

/// Myers' greedy way through what is between the common ends; all of one, then all of the other,
/// where they have too little in common.
fn shortest<'a>(old: &[&'a str], new: &[&'a str]) -> Vec<Line<'a>> {
    let of = |mark| move |text: &&'a str| Line { mark, text };
    let middle = middle_of(old, new);
    let Some(trace) = trace(old, new) else {
        let gone = old.iter().map(of(Mark::Gone));
        return gone.chain(new.iter().map(of(Mark::New))).collect();
    };
    let (mut x, mut y) = (old.len(), new.len());
    let mut lines = Vec::with_capacity(x.max(y));
    for (step, reach) in trace.iter().enumerate().skip(1).rev() {
        let at = middle + x - y;
        let is_new = comes_down(reach, at, middle, step);
        let from_x = if is_new { reach[at + 1] } else { reach[at - 1] };
        // Along what both have, back to the one line that differs.
        let after = from_x + usize::from(!is_new);
        lines.extend(old[after..x].iter().rev().map(of(Mark::Same)));
        y -= x - after;
        x = after;
        if is_new {
            y -= 1;
            lines.push(of(Mark::New)(&new[y]));
        } else {
            x -= 1;
            lines.push(of(Mark::Gone)(&old[x]));
        }
    }
    lines.extend(old[..x].iter().rev().map(of(Mark::Same)));
    lines.reverse();
    lines
}

/// Where the diagonal both begin on stands in a [`Reach`].
fn middle_of(old: &[&str], new: &[&str]) -> usize {
    (old.len() + new.len()).min(MAX_STEPS) + 1
}

/// Whether the way onto the diagonal `at` takes a line of the new text, rather than one of the old.
fn comes_down(reach: &Reach, at: usize, middle: usize, step: usize) -> bool {
    at + step == middle || (at != middle + step && reach[at - 1] < reach[at + 1])
}

/// What was reached before each step; none where the ends are too far apart.
fn trace(old: &[&str], new: &[&str]) -> Option<Vec<Reach>> {
    let middle = middle_of(old, new);
    let mut reach: Reach = vec![0; 2 * middle + 1];
    let mut trace = Vec::new();
    for step in 0..middle {
        trace.push(reach.clone());
        for at in (middle - step..=middle + step).step_by(2) {
            let mut x = if comes_down(&reach, at, middle, step) {
                reach[at + 1]
            } else {
                reach[at - 1] + 1
            };
            let mut y = x + middle - at;
            while x < old.len() && y < new.len() && old[x] == new[y] {
                (x, y) = (x + 1, y + 1);
            }
            reach[at] = x;
            if x >= old.len() && y >= new.len() {
                return Some(trace);
            }
        }
    }
    None
}

/// The changes with the lines around them, each with how many lines it has.
fn hunks(script: &[Line<'_>]) -> Vec<(PatchHunk, usize)> {
    let changed = script.iter().enumerate();
    let changed = changed.filter(|(_, line)| line.mark != Mark::Same);
    let mut spans: Vec<(usize, usize)> = Vec::new();
    for (at, _) in changed {
        let (from, to) = (
            at.saturating_sub(CONTEXT),
            (at + CONTEXT + 1).min(script.len()),
        );
        match spans.last_mut() {
            Some((_, end)) if from <= *end => *end = to,
            _ => spans.push((from, to)),
        }
    }
    let (mut at, mut old_line, mut new_line) = (0, 1, 1);
    let mut hunks = Vec::with_capacity(spans.len());
    for (from, to) in spans {
        let count = |lines: &[Line<'_>], but: Mark| {
            saturate(lines.iter().filter(|line| line.mark != but).count())
        };
        old_line += count(&script[at..from], Mark::New);
        new_line += count(&script[at..from], Mark::Gone);
        let lines = &script[from..to];
        let (old_lines, new_lines) = (count(lines, Mark::New), count(lines, Mark::Gone));
        let hunk = PatchHunk {
            // A side without a line stands behind the one before it, as in unified text.
            old_start: old_line - u32::from(old_lines == 0),
            old_lines,
            new_start: new_line - u32::from(new_lines == 0),
            new_lines,
            lines: lines.iter().map(shown).collect(),
        };
        (old_line, new_line) = (old_line + old_lines, new_line + new_lines);
        at = to;
        hunks.push((hunk, lines.len()));
    }
    hunks
}

fn shown(line: &Line<'_>) -> String {
    let mark = match line.mark {
        Mark::Same => ' ',
        Mark::Gone => '-',
        Mark::New => '+',
    };
    let text = line.text.strip_suffix('\r').unwrap_or(line.text);
    format!("{mark}{}", cut_chars(text, MAX_LINE_CHARS))
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;
    use proptest::prelude::*;

    use super::*;

    fn hunk(at: [u32; 4], lines: &[&str]) -> PatchHunk {
        let [old_start, old_lines, new_start, new_lines] = at;
        PatchHunk {
            old_start,
            old_lines,
            new_start,
            new_lines,
            lines: lines.iter().map(|line| (*line).to_owned()).collect(),
        }
    }

    #[test]
    fn a_changed_line_stands_among_its_neighbours() {
        let old = "1\n2\n3\n4\n5\n6\n7\n8\n9\n";
        let new = "1\n2\n3\n4\nfive\n6\n7\n8\n9\n";
        let diff = between(old, new);
        let lines = [" 2", " 3", " 4", "-5", "+five", " 6", " 7", " 8"];
        assert_eq!(diff.hunks, [hunk([2, 7, 2, 7], &lines)]);
        assert_eq!((diff.added, diff.removed, diff.cut_lines), (1, 1, 0));
    }

    #[test]
    fn a_new_file_and_an_emptied_one_have_one_side() {
        let new = between("", "a\nb");
        assert_eq!(new.hunks, [hunk([0, 0, 1, 2], &["+a", "+b"])]);
        let gone = between("a\nb\n", "");
        assert_eq!(gone.hunks, [hunk([1, 2, 0, 0], &["-a", "-b"])]);
        assert_eq!(between("a\n", "a\n"), Diff::default());
        assert_eq!(between("", ""), Diff::default());
    }

    #[test]
    fn a_long_change_is_cut_but_counted_whole() {
        let new: String = (0..5000).map(|n| format!("{n}\n")).collect();
        let diff = between("", &new);
        assert_eq!((diff.added, diff.cut_lines), (5000, 5000));
        assert_eq!(diff.hunks, []);
    }

    #[test]
    fn versions_with_little_in_common_are_told_apart_at_once() {
        let text = |word: &str| -> String { (0..9000).map(|n| format!("{word}{n}\n")).collect() };
        let diff = between(&text("old "), &text("new "));
        assert_eq!((diff.added, diff.removed), (9000, 9000));
    }

    fn side(diff: &[Line<'_>], but: Mark) -> Vec<String> {
        let lines = diff.iter().filter(|line| line.mark != but);
        lines.map(|line| line.text.to_owned()).collect()
    }

    proptest! {
        #[test]
        fn both_versions_can_be_read_off_the_change(old in "[abc\n]{0,60}", new in "[abc\n]{0,60}") {
            let (old, new) = (lines_of(&old), lines_of(&new));
            let script = script(&old, &new);
            prop_assert_eq!(side(&script, Mark::New), old);
            prop_assert_eq!(side(&script, Mark::Gone), new);
        }
    }
}
