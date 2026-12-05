//! `composerSend.ts`'s wait for an attached image: the CLI's `[Image #N]` markers in the prompt
//! box, in the last rows.

use std::sync::LazyLock;

use regex::Regex;

use crate::js_text;

/// The rows `waitForAttachment` reads.
pub const TAIL_ROWS: usize = 12;

/// The box wraps at a marker's space too.
static MARKER: LazyLock<Regex> = LazyLock::new(|| js_text::regex(r"\[Image[{S}]+#[0-9]+\]"));
/// The prompt box's upper and lower edges, the CLI's rules or the mock's rounded corners.
static EDGE: LazyLock<Regex> = LazyLock::new(|| js_text::regex(r"─{8,}"));

/// The markers between the box's edges, the last two in `tail`, or in all of a tail with fewer:
/// the `count`th image is attached once this is at least `count`. A message above the box shows
/// the markers of its pictures too.
pub fn attached_images(tail: &str) -> usize {
    let rows: Vec<&str> = tail.split('\n').collect();
    let mut edges = (0..rows.len())
        .rev()
        .filter(|&row| EDGE.is_match(rows[row]));
    let inside = match (edges.next(), edges.next()) {
        (Some(lower), Some(upper)) => &rows[upper + 1..lower],
        _ => &rows[..],
    };
    MARKER.find_iter(&inside.join("\n")).count()
}

/// Whether a `Screen::fresh_tail` holds the whole prompt box: two edges. Its markers are then
/// counted as on the whole tail.
pub fn is_fresh_enough(fresh: &str) -> bool {
    fresh
        .split('\n')
        .filter(|line| EDGE.is_match(line))
        .nth(1)
        .is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    // composerSend.test.ts: the tail it attaches with, and the empty one it gives up on.
    #[test]
    fn counts_the_markers_the_cli_draws() {
        assert_eq!(attached_images("> [Image #1]"), 1);
        assert_eq!(attached_images(""), 0);
        assert_eq!(attached_images("> [Image #1] [Image #2] what"), 2);
    }

    // Claude Code 2.1.337 after a picture was sent: its message and the file read above the box.
    #[test]
    fn counts_the_markers_in_the_prompt_box_alone() {
        let rule = "─".repeat(40);
        let tail = |input: &str| {
            [
                "❯ [Image #1] what is this",
                "  ⎿  [Image #1]",
                "",
                "● A cat.",
                "",
                &rule,
                input,
                &rule,
                "  ⏸ manual mode on",
            ]
            .join("\n")
        };
        assert_eq!(attached_images(&tail("❯ ")), 0);
        assert_eq!(attached_images(&tail("❯ [Image #2] ")), 1);
    }

    // Claude Code 2.1.337 in 57 columns, five pictures attached.
    #[test]
    fn counts_a_marker_the_box_wrapped() {
        let rule = "─".repeat(57);
        let tail = [
            &rule,
            "❯ [Image #1] [Image #2] [Image #3] [Image #4] [Image",
            "  #5]",
            &rule,
            "  ⏸ manual mode on",
        ]
        .join("\n");
        assert_eq!(attached_images(&tail), 5);
    }

    #[test]
    fn counts_only_whole_markers_with_ascii_digits() {
        assert_eq!(
            attached_images("[Image #] [image #1] [Image #１] [Image #12"),
            0
        );
        assert_eq!(attached_images("[Image #12]"), 1);
    }
}
