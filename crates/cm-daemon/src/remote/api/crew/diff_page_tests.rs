use cm_remote::api::CrewDiffFile;
use cm_remote::api::limits::CREW_PAGE_BYTES;
use pretty_assertions::assert_eq;

use super::*;

fn line(sign: char, at: usize) -> String {
    format!("{sign}第 {at:04} 行：一個月的雨量，晴時多雲偶陣雨，氣溫二十到二十八度")
}

fn hunk(old: (u32, u32), new: (u32, u32), lines: Vec<String>) -> CrewDiffHunk {
    CrewDiffHunk {
        old_start: old.0,
        old_lines: old.1,
        new_start: new.0,
        new_lines: new.1,
        lines,
    }
}

/// A new file of `lines` lines: one hunk.
fn added(lines: usize) -> CrewDiffHunk {
    let count = u32::try_from(lines).unwrap();
    hunk(
        (0, 0),
        (1, count),
        (0..lines).map(|at| line('+', at)).collect(),
    )
}

fn answer() -> CrewTaskDiff {
    CrewTaskDiff {
        task: "t00001".to_owned(),
        file: Some("f1".to_owned()),
        ..CrewTaskDiff::default()
    }
}

/// Every page by `next`, each checked to fit; at most 100.
fn pages(answer: &CrewTaskDiff, hunks: &[CrewDiffHunk]) -> Vec<CrewTaskDiff> {
    let mut read = Vec::new();
    let mut after = None;
    while read.len() < 100 {
        let page = page(answer, hunks, after.as_deref()).unwrap();
        assert!(fit::len(&page) <= CREW_PAGE_BYTES, "page {}", read.len());
        after = page.next.clone();
        read.push(page);
        if after.is_none() {
            break;
        }
    }
    read
}

fn lines_of(pages: &[CrewTaskDiff]) -> Vec<String> {
    pages
        .iter()
        .flat_map(|page| &page.hunks)
        .flat_map(|hunk| hunk.lines.clone())
        .collect()
}

#[test]
fn a_hunk_larger_than_a_page_is_read_whole_in_pieces_numbered_where_they_stand() {
    let whole = added(3000);
    let read = pages(&answer(), std::slice::from_ref(&whole));
    assert!(read.len() > 1, "{} pages", read.len());
    assert!(read.iter().all(|page| !page.is_cut));
    assert_eq!(lines_of(&read), whole.lines);
    let mut next_line = 1;
    for piece in read.iter().flat_map(|page| &page.hunks) {
        let held = u32::try_from(piece.lines.len()).unwrap();
        assert_eq!(
            (piece.old_start, piece.old_lines),
            (0, 0),
            "nothing of the old file"
        );
        assert_eq!((piece.new_start, piece.new_lines), (next_line, held));
        next_line += held;
    }
    assert_eq!(
        read[0].next.as_deref().map(|next| next.contains('_')),
        Some(true)
    );
}

#[test]
fn whole_hunks_go_on_by_their_index_and_a_large_one_among_them_in_pieces() {
    let small = |at: u32| {
        hunk(
            (at, 1),
            (at, 1),
            vec![line('-', at as usize), line('+', at as usize)],
        )
    };
    let mut hunks: Vec<CrewDiffHunk> = (1..=400).map(|at| small(at * 10)).collect();
    let mut large = added(2500);
    large.old_start = 5000;
    large.old_lines = 0;
    large.new_start = 5001;
    hunks.insert(200, large);
    let read = pages(&answer(), &hunks);
    let all: Vec<String> = hunks.iter().flat_map(|hunk| hunk.lines.clone()).collect();
    assert_eq!(lines_of(&read), all, "every line once, in order");
    let cursors: Vec<&str> = read
        .iter()
        .filter_map(|page| page.next.as_deref())
        .collect();
    assert!(
        cursors.iter().any(|next| !next.contains('_')),
        "{cursors:?}"
    );
    assert!(cursors.iter().any(|next| next.contains('_')), "{cursors:?}");
}

#[test]
fn a_piece_of_a_changed_hunk_is_numbered_as_git_numbers_that_range() {
    let lines = vec![
        " a".to_owned(),
        "-b".to_owned(),
        "-c".to_owned(),
        "+B".to_owned(),
        " d".to_owned(),
        "+e".to_owned(),
        "\\ No newline at end of file".to_owned(),
    ];
    let whole = hunk((10, 4), (20, 4), lines);
    let middle = piece(&whole, 1, 4);
    assert_eq!(
        (
            middle.old_start,
            middle.old_lines,
            middle.new_start,
            middle.new_lines
        ),
        (11, 2, 21, 1)
    );
    let only_added = piece(&whole, 5, 7);
    assert_eq!(
        (
            only_added.old_start,
            only_added.old_lines,
            only_added.new_start,
            only_added.new_lines
        ),
        (13, 0, 23, 1),
        "an empty range names the line before it"
    );
    assert_eq!(piece(&whole, 0, 7), whole);
}

#[test]
fn a_cursor_it_never_gave_is_refused() {
    let hunks = [added(10), added(3)];
    for after in ["x1", "n", "n3", "n0_10", "n1_", "n_1", "n1_3", "n-1"] {
        assert!(
            matches!(
                page(&answer(), &hunks, Some(after)),
                Err(ApiError::Invalid { .. })
            ),
            "{after}"
        );
    }
    for after in ["n0", "n1", "n2", "n0_9", "n1_2"] {
        assert!(page(&answer(), &hunks, Some(after)).is_ok(), "{after}");
    }
    let end = page(&answer(), &hunks, Some("n2")).unwrap();
    assert!(end.hunks.is_empty() && end.next.is_none());
}

#[test]
fn the_list_of_files_goes_when_not_one_line_fits_beside_it() {
    let listed = CrewTaskDiff {
        files: (0..2000)
            .map(|at| CrewDiffFile {
                id: format!("f{at}"),
                path: format!("{}/{at}.txt", "deep".repeat(20)),
                ..CrewDiffFile::default()
            })
            .collect(),
        ..answer()
    };
    let read = page(&listed, &[added(5)], None).unwrap();
    assert!(read.files.is_empty() && read.is_cut);
    assert_eq!(read.hunks[0].lines.len(), 5);
}
