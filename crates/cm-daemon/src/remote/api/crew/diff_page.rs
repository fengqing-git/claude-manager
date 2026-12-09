//! One file's hunks a page at a time (`crew.taskDiff`): whole hunks while they fit, and a hunk
//! larger than a page in pieces, each numbered as git would number that range, so that `next`
//! reads every line. `n<hunk>` starts a page at a hunk, `n<hunk>_<line>` at a line within one.

use cm_remote::api::{ApiError, CrewDiffHunk, CrewTaskDiff};

use super::fit;

/// Where a page starts or ends: a hunk, and a line within it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct At {
    hunk: usize,
    line: usize,
}

impl At {
    fn cursor(self) -> String {
        if self.line == 0 {
            format!("n{}", self.hunk)
        } else {
            format!("n{}_{}", self.hunk, self.line)
        }
    }
}

fn invalid() -> ApiError {
    ApiError::Invalid {
        field: "after".to_owned(),
    }
}

/// Where the page after `after` starts.
fn start(after: Option<&str>, hunks: &[CrewDiffHunk]) -> Result<At, ApiError> {
    let Some(after) = after else {
        return Ok(At { hunk: 0, line: 0 });
    };
    let rest = after.strip_prefix('n').ok_or_else(invalid)?;
    let (hunk, line) = rest.split_once('_').unwrap_or((rest, "0"));
    let at = At {
        hunk: hunk.parse().map_err(|_| invalid())?,
        line: line.parse().map_err(|_| invalid())?,
    };
    let is_within = match hunks.get(at.hunk) {
        Some(hunk) => at.line == 0 || at.line < hunk.lines.len(),
        None => at.hunk == hunks.len() && at.line == 0,
    };
    is_within.then_some(at).ok_or_else(invalid)
}

/// Of `lines`, those of the old file and those of the new.
fn counts(lines: &[String]) -> (u32, u32) {
    lines.iter().fold((0u32, 0u32), |(old, new), line| {
        match line.as_bytes().first() {
            Some(b'-') => (old.saturating_add(1), new),
            Some(b'+') => (old, new.saturating_add(1)),
            Some(b'\\') => (old, new),
            _ => (old.saturating_add(1), new.saturating_add(1)),
        }
    })
}

/// Where a range starts, as git numbers it: its first line, or the line before it when it holds
/// none. `start` and `lines` are the hunk's, `before` the lines of it before the range.
fn range_start(start: u32, lines: u32, before: u32, held: u32) -> u32 {
    let first = if lines == 0 {
        start.saturating_add(1)
    } else {
        start
    };
    let at = first.saturating_add(before);
    if held == 0 { at.saturating_sub(1) } else { at }
}

/// Lines `from..to` of `hunk`, numbered where they stand.
fn piece(hunk: &CrewDiffHunk, from: usize, to: usize) -> CrewDiffHunk {
    let to = to.min(hunk.lines.len());
    let from = from.min(to);
    if from == 0 && to == hunk.lines.len() {
        return hunk.clone();
    }
    let lines = hunk.lines.get(from..to).unwrap_or_default();
    let (old_before, new_before) = counts(hunk.lines.get(..from).unwrap_or_default());
    let (old_lines, new_lines) = counts(lines);
    CrewDiffHunk {
        old_start: range_start(hunk.old_start, hunk.old_lines, old_before, old_lines),
        old_lines,
        new_start: range_start(hunk.new_start, hunk.new_lines, new_before, new_lines),
        new_lines,
        lines: lines.to_vec(),
    }
}

/// The page from `at` up to `end`, which says where the next one starts.
fn made(answer: &CrewTaskDiff, hunks: &[CrewDiffHunk], at: At, end: At) -> CrewTaskDiff {
    let mut shown = Vec::new();
    for (index, hunk) in hunks.iter().enumerate().take(end.hunk + 1).skip(at.hunk) {
        let from = if index == at.hunk { at.line } else { 0 };
        let to = if index == end.hunk {
            end.line
        } else {
            hunk.lines.len()
        };
        if index < end.hunk || to > from {
            shown.push(piece(hunk, from, to));
        }
    }
    CrewTaskDiff {
        hunks: shown,
        next: (end.hunk < hunks.len()).then(|| end.cursor()),
        ..answer.clone()
    }
}

/// From `at` on: as many whole hunks as fit, or as many lines of the first as fit, one at least.
fn fill(answer: &CrewTaskDiff, hunks: &[CrewDiffHunk], at: At) -> CrewTaskDiff {
    let Some(first) = hunks.get(at.hunk) else {
        return made(answer, hunks, at, at);
    };
    let mut count = hunks.len() - at.hunk;
    loop {
        let end = At {
            hunk: at.hunk + count,
            line: 0,
        };
        let page = made(answer, hunks, at, end);
        if count == 1 && first.lines.len() <= at.line + 1 || fit::fits_page(&page) {
            return page;
        }
        if count == 1 {
            break;
        }
        count = (count * 3 / 4).clamp(1, count - 1);
    }
    let lines_to = |line: usize| At {
        hunk: at.hunk,
        line,
    };
    let (mut fitting, mut over) = (at.line + 1, first.lines.len());
    while over - fitting > 1 {
        let middle = fitting + (over - fitting) / 2;
        if fit::fits_page(&made(answer, hunks, at, lines_to(middle))) {
            fitting = middle;
        } else {
            over = middle;
        }
    }
    made(answer, hunks, at, lines_to(fitting))
}

/// The page of `hunks` after `after`, with what `answer` says of the file. When not one line fits
/// beside the list of files, the list goes.
pub(super) fn page(
    answer: &CrewTaskDiff,
    hunks: &[CrewDiffHunk],
    after: Option<&str>,
) -> Result<CrewTaskDiff, ApiError> {
    let at = start(after, hunks)?;
    let page = fill(answer, hunks, at);
    if fit::fits_page(&page) || answer.files.is_empty() {
        return Ok(page);
    }
    let bare = CrewTaskDiff {
        files: Vec::new(),
        is_cut: true,
        ..answer.clone()
    };
    Ok(fill(&bare, hunks, at))
}

#[cfg(test)]
#[path = "diff_page_tests.rs"]
mod tests;
