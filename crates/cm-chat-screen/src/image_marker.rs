//! `composerSend.ts`'s wait for an attached image: the CLI's `[Image #N]` markers in the last
//! rows.

use std::sync::LazyLock;

use regex::Regex;

use crate::js_text;

/// The rows `waitForAttachment` reads.
pub const TAIL_ROWS: usize = 12;

static MARKER: LazyLock<Regex> = LazyLock::new(|| js_text::regex(r"\[Image #[0-9]+\]"));
/// The prompt box's upper and lower edges, the CLI's rules or the mock's rounded corners.
static EDGE: LazyLock<Regex> = LazyLock::new(|| js_text::regex(r"─{8,}"));

/// `tail.match(/\[Image #\d+\]/g)?.length ?? 0`: the `count`th image is attached once this is at
/// least `count`.
pub fn attached_images(tail: &str) -> usize {
    MARKER.find_iter(tail).count()
}

/// Whether a `Screen::fresh_tail` holds the whole prompt box: two edges. The markers in the box
/// are then all counted; those the app also counts in older rows above it are not, so the count
/// can come out lower than on the whole tail, never higher.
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

    #[test]
    fn counts_only_whole_markers_with_ascii_digits() {
        assert_eq!(
            attached_images("[Image #] [image #1] [Image #１] [Image #12"),
            0
        );
        assert_eq!(attached_images("[Image #12]"), 1);
    }
}
