//! The marked block that makes the user's own SSH settings read Claude Manager's: three lines
//! put before everything else in the file, and later removed so that every other byte is as
//! it was. `ssh` takes the first value it finds for each option and reads an `Include` under
//! a `Host` only for that host, so the block has to come first.

use std::ops::Range;

const BLOCK_START: &str = "# >>> claude-manager >>>";
const BLOCK_END: &str = "# <<< claude-manager <<<";
const INCLUDE: &str = "Include ";
const BYTE_ORDER_MARK: &[u8] = b"\xEF\xBB\xBF";

/// The block's lines for the managed folder named `folder` inside `~/.ssh`.
pub(super) fn block(folder: &str) -> [String; 3] {
    [
        BLOCK_START.to_owned(),
        format!("{INCLUDE}{folder}/config"),
        BLOCK_END.to_owned(),
    ]
}

/// `contents` with `block` as its first lines, or `None` when the block already leads. A
/// copy further down, where `ssh` would not read it for every host, moves up. The block takes
/// the line breaks the file uses and goes after a byte order mark, which only counts first.
pub(super) fn with_block(contents: &[u8], block: &[String; 3]) -> Option<Vec<u8>> {
    if leads(contents, block) {
        return None;
    }
    let rest = without_block(contents, block);
    let rest = rest.as_deref().unwrap_or(contents);
    let line_break = line_break(rest);
    let start = mark_len(rest);
    let mut updated = rest[..start].to_vec();
    for line in block {
        updated.extend_from_slice(line.as_bytes());
        updated.extend_from_slice(line_break);
    }
    updated.extend_from_slice(&rest[start..]);
    Some(updated)
}

/// `contents` without every copy of `block` and its line breaks, or `None` when it has none.
pub(super) fn without_block(contents: &[u8], block: &[String; 3]) -> Option<Vec<u8>> {
    let copies = copies(contents, block);
    if copies.is_empty() {
        return None;
    }
    let mut remaining = Vec::with_capacity(contents.len());
    let mut kept_from = 0;
    for copy in copies {
        remaining.extend_from_slice(&contents[kept_from..copy.start]);
        kept_from = copy.end;
    }
    remaining.extend_from_slice(&contents[kept_from..]);
    Some(remaining)
}

/// Whether `block` is in `contents` with nothing before it that `ssh` acts on: only blank
/// lines, comments and other blocks of Claude Manager's, such as another profile's.
pub(super) fn leads(contents: &[u8], block: &[String; 3]) -> bool {
    let lines = lines(contents);
    let text = |index: usize| lines.get(index).map(|line| &contents[line.text.clone()]);
    let mut index = 0;
    while index < lines.len() {
        if is_block_at(contents, &lines, index, block) {
            return true;
        }
        let is_other_block = text(index) == Some(BLOCK_START.as_bytes())
            && text(index + 1).is_some_and(|line| line.starts_with(INCLUDE.as_bytes()))
            && text(index + 2) == Some(BLOCK_END.as_bytes());
        if is_other_block {
            index += 3;
        } else if text(index).is_some_and(is_inert) {
            index += 1;
        } else {
            return false;
        }
    }
    false
}

/// A blank line or a comment.
fn is_inert(line: &[u8]) -> bool {
    let line = line.trim_ascii_start();
    line.is_empty() || line.starts_with(b"#")
}

/// One line: its text, and the text with the line break that ends it.
struct Line {
    text: Range<usize>,
    whole: Range<usize>,
}

/// The lines of `contents`. A byte order mark is not part of the first line, and a line may
/// end in either kind of line break: editors rewrite them.
fn lines(contents: &[u8]) -> Vec<Line> {
    let mut lines = Vec::new();
    let mut start = mark_len(contents);
    while start < contents.len() {
        let next = contents[start..]
            .iter()
            .position(|&byte| byte == b'\n')
            .map_or(contents.len(), |offset| start + offset + 1);
        let mut end = next;
        if contents[start..end].ends_with(b"\n") {
            end -= 1;
        }
        if contents[start..end].ends_with(b"\r") {
            end -= 1;
        }
        lines.push(Line {
            text: start..end,
            whole: start..next,
        });
        start = next;
    }
    lines
}

fn is_block_at(contents: &[u8], lines: &[Line], index: usize, block: &[String; 3]) -> bool {
    block.iter().enumerate().all(|(offset, expected)| {
        lines
            .get(index + offset)
            .is_some_and(|line| contents[line.text.clone()] == *expected.as_bytes())
    })
}

/// Where each copy of `block` is, line breaks included.
fn copies(contents: &[u8], block: &[String; 3]) -> Vec<Range<usize>> {
    let lines = lines(contents);
    let mut copies = Vec::new();
    let mut index = 0;
    while index < lines.len() {
        if is_block_at(contents, &lines, index, block) {
            copies.push(lines[index].whole.start..lines[index + 2].whole.end);
            index += 3;
        } else {
            index += 1;
        }
    }
    copies
}

fn mark_len(contents: &[u8]) -> usize {
    if contents.starts_with(BYTE_ORDER_MARK) {
        BYTE_ORDER_MARK.len()
    } else {
        0
    }
}

/// The line break the file's first line ends with; a plain line feed when it has none.
fn line_break(contents: &[u8]) -> &'static [u8] {
    match contents.iter().position(|&byte| byte == b'\n') {
        Some(index) if index > 0 && contents[index - 1] == b'\r' => b"\r\n",
        _ => b"\n",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ours() -> [String; 3] {
        block("claude-manager.d")
    }

    fn text(block: &[String; 3], line_break: &str) -> String {
        block
            .iter()
            .map(|line| format!("{line}{line_break}"))
            .collect()
    }

    #[test]
    fn spells_the_block_for_each_folder() {
        assert_eq!(
            text(&ours(), "\n"),
            "# >>> claude-manager >>>\nInclude claude-manager.d/config\n# <<< claude-manager <<<\n"
        );
        assert_eq!(
            block("claude-manager-dev.d")[1],
            "Include claude-manager-dev.d/config"
        );
    }

    #[test]
    fn adding_then_removing_restores_every_byte() {
        let bodies: &[&[u8]] = &[
            b"",
            b"\n",
            b"\n\n# mine\n",
            b"Host work\n  User me\n",
            b"Host work\n  User me",
            b"Host work\r\n  User me\r\n",
            b"Host work\r\n  User me",
            b"Host work\r\n  User me\n\nHost other\n",
            b"Host work\r",
            b"# >>> claude-manager >>>\nInclude elsewhere/config\n",
            b"Include claude-manager.d/config\n# <<< claude-manager <<<\n",
            "Host caf\u{e9}\n  User \u{4f60}\u{597d}\n".as_bytes(),
            b"\xff\xfe not text\n\0\n",
        ];
        let block = ours();
        for body in bodies {
            for mark in [&b""[..], BYTE_ORDER_MARK] {
                let original = [mark, body].concat();
                let added = with_block(&original, &block).unwrap();
                assert!(leads(&added, &block), "{original:?}");
                assert!(
                    added.starts_with(mark),
                    "the mark stays first: {original:?}"
                );
                assert_eq!(
                    with_block(&added, &block),
                    None,
                    "adding twice: {original:?}"
                );
                assert_eq!(
                    without_block(&added, &block).unwrap(),
                    original,
                    "{:?}",
                    String::from_utf8_lossy(&original)
                );
            }
        }
    }

    #[test]
    fn the_block_takes_the_line_breaks_of_the_file() {
        let block = ours();
        let unix = with_block(b"Host a\n", &block).unwrap();
        assert_eq!(unix, format!("{}Host a\n", text(&block, "\n")).as_bytes());
        let windows = with_block(b"\xEF\xBB\xBFHost a\r\n  User b", &block).unwrap();
        assert_eq!(
            windows,
            format!("\u{feff}{}Host a\r\n  User b", text(&block, "\r\n")).as_bytes()
        );
        assert_eq!(
            with_block(b"", &block).unwrap(),
            text(&block, "\n").as_bytes()
        );
    }

    #[test]
    fn a_block_ssh_would_not_read_for_every_host_moves_to_the_top() {
        let block = ours();
        let below = format!("Host work\n  User me\n{}Host other\n", text(&block, "\n"));
        assert!(!leads(below.as_bytes(), &block));
        let moved = with_block(below.as_bytes(), &block).unwrap();
        assert_eq!(
            moved,
            format!("{}Host work\n  User me\nHost other\n", text(&block, "\n")).as_bytes()
        );
        let after_an_option = format!("ForwardAgent yes\n{}", text(&block, "\n"));
        assert_eq!(
            with_block(after_an_option.as_bytes(), &block).unwrap(),
            format!("{}ForwardAgent yes\n", text(&block, "\n")).as_bytes()
        );
    }

    #[test]
    fn comments_and_other_profiles_blocks_may_come_first() {
        let block = ours();
        let dev = super::block("claude-manager-dev.d");
        let both = format!(
            "\n# my hosts\n{}{}Host a\n",
            text(&dev, "\n"),
            text(&block, "\n")
        );
        assert!(leads(both.as_bytes(), &block));
        assert!(leads(both.as_bytes(), &dev));
        assert_eq!(with_block(both.as_bytes(), &block), None);
        assert_eq!(with_block(both.as_bytes(), &dev), None);
        assert_eq!(
            without_block(both.as_bytes(), &block).unwrap(),
            format!("\n# my hosts\n{}Host a\n", text(&dev, "\n")).as_bytes()
        );
    }

    #[test]
    fn removes_the_block_whatever_an_editor_did_to_its_line_breaks() {
        let block = ours();
        let converted = format!("{}Host a\r\n", text(&block, "\r\n"));
        assert!(leads(converted.as_bytes(), &block));
        assert_eq!(
            without_block(converted.as_bytes(), &block).unwrap(),
            b"Host a\r\n"
        );
        let mixed = format!("{}\r\n{}\n{}\r\nHost a\n", block[0], block[1], block[2]);
        assert_eq!(
            without_block(mixed.as_bytes(), &block).unwrap(),
            b"Host a\n"
        );
        let last = format!("Host a\n{}", text(&block, "\n"));
        let last = last.trim_end();
        assert_eq!(without_block(last.as_bytes(), &block).unwrap(), b"Host a\n");
        let twice = format!("{}x\n{}", text(&block, "\n"), text(&block, "\n"));
        assert_eq!(without_block(twice.as_bytes(), &block).unwrap(), b"x\n");
    }

    #[test]
    fn only_whole_unchanged_blocks_count() {
        let block = ours();
        for changed in [
            format!("  {}", text(&block, "\n")),
            text(&block, "\n").replace("claude-manager.d/config", "claude-manager.d/config2"),
            text(&block, "\n").replace("Include", "include"),
            format!("{}\n{}\n", block[0], block[2]),
            format!("{}\n{}\n\n{}\n", block[0], block[1], block[2]),
            "unrelated\n".to_owned(),
        ] {
            assert!(!leads(changed.as_bytes(), &block), "{changed}");
            assert_eq!(without_block(changed.as_bytes(), &block), None, "{changed}");
        }
    }
}
