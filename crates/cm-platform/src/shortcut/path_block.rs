//! The `PATH` block itself: three marked lines, added after everything else in a startup file
//! and later removed so that every other byte is as it was.

use std::path::Path;

use crate::shell::ShellKind;

const BLOCK_START: &str = "# >>> claude-manager >>>";
const BLOCK_END: &str = "# <<< claude-manager <<<";

/// The block that puts `dir` first in `PATH`, spelled with `$HOME` when `dir` is inside
/// `home`. Three lines, without a final line break.
pub fn path_block(kind: ShellKind, dir: &Path, home: &Path) -> String {
    let spelled = match dir.strip_prefix(home) {
        Ok(rest) if !rest.as_os_str().is_empty() => {
            format!("$HOME/{}", escape(kind, &rest.to_string_lossy()))
        }
        _ => escape(kind, &dir.to_string_lossy()),
    };
    let line = match kind {
        ShellKind::Zsh | ShellKind::Bash => format!("export PATH=\"{spelled}:$PATH\""),
        ShellKind::Fish => format!("set -gx PATH \"{spelled}\" $PATH"),
    };
    format!("{BLOCK_START}\n{line}\n{BLOCK_END}")
}

/// Escapes text for the inside of double quotes.
fn escape(kind: ShellKind, text: &str) -> String {
    let special: &[char] = match kind {
        ShellKind::Zsh | ShellKind::Bash => &['"', '\\', '$', '`'],
        ShellKind::Fish => &['"', '\\', '$'],
    };
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        if special.contains(&character) {
            escaped.push('\\');
        }
        escaped.push(character);
    }
    escaped
}

/// `contents` with `block` appended, or `None` when it is there already. A file that does not
/// end with a line break keeps not ending with one, so removing the block restores it exactly.
pub(super) fn with_block(contents: &[u8], block: &str) -> Option<Vec<u8>> {
    if find_block(contents, block).is_some() {
        return None;
    }
    let mut updated = contents.to_vec();
    if contents.is_empty() || contents.ends_with(b"\n") {
        updated.extend_from_slice(block.as_bytes());
        updated.push(b'\n');
    } else {
        updated.push(b'\n');
        updated.extend_from_slice(block.as_bytes());
    }
    Some(updated)
}

/// `contents` without every copy of `block` and the line break that came with it, or `None`
/// when it is not there.
pub(super) fn without_block(contents: &[u8], block: &str) -> Option<Vec<u8>> {
    let mut start = find_block(contents, block)?;
    let mut remaining = contents.to_vec();
    loop {
        let end = start + block.len();
        remaining = if remaining.get(end) == Some(&b'\n') {
            [&remaining[..start], &remaining[end + 1..]].concat()
        } else {
            // The block ends the file without a line break; its line break is the one before.
            remaining[..start.saturating_sub(1)].to_vec()
        };
        match find_block(&remaining, block) {
            Some(next) => start = next,
            None => return Some(remaining),
        }
    }
}

/// Where `block` starts as a run of whole lines in `contents`.
pub(super) fn find_block(contents: &[u8], block: &str) -> Option<usize> {
    let needle = block.as_bytes();
    if needle.is_empty() || contents.len() < needle.len() {
        return None;
    }
    (0..=contents.len() - needle.len()).find(|&start| {
        let end = start + needle.len();
        contents[start..end] == *needle
            && (start == 0 || contents[start - 1] == b'\n')
            && (end == contents.len() || contents[end] == b'\n')
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: &str = "/Users/alice";

    fn block() -> String {
        path_block(
            ShellKind::Zsh,
            Path::new("/Users/alice/.local/bin"),
            Path::new(HOME),
        )
    }

    #[test]
    fn spells_the_block_for_each_shell() {
        assert_eq!(
            block(),
            "# >>> claude-manager >>>\nexport PATH=\"$HOME/.local/bin:$PATH\"\n# <<< claude-manager <<<"
        );
        let dev = Path::new("/Users/alice/.local/share/dev.zoe.claude-manager.dev/bin");
        assert!(
            path_block(ShellKind::Bash, dev, Path::new(HOME)).contains(
                "export PATH=\"$HOME/.local/share/dev.zoe.claude-manager.dev/bin:$PATH\""
            )
        );
        assert!(
            path_block(
                ShellKind::Fish,
                Path::new("/Users/alice/bin"),
                Path::new(HOME)
            )
            .contains("\nset -gx PATH \"$HOME/bin\" $PATH\n")
        );
        let odd = path_block(
            ShellKind::Zsh,
            Path::new("/opt/my \"$x`/bin"),
            Path::new(HOME),
        );
        assert!(
            odd.contains(r#"export PATH="/opt/my \"\$x\`/bin:$PATH""#),
            "{odd}"
        );
    }

    #[test]
    fn adding_then_removing_restores_every_byte() {
        let block = block();
        let cases: &[&[u8]] = &[
            b"",
            b"alias ll='ls -l'\n",
            b"alias ll='ls -l'",
            b"\n\n",
            b"# >>> claude-manager >>>\nexport PATH=\"/other:$PATH\"\n# <<< claude-manager <<<\n",
        ];
        for original in cases {
            let added = with_block(original, &block).unwrap();
            assert!(find_block(&added, &block).is_some());
            assert_eq!(
                with_block(&added, &block),
                None,
                "adding twice changes nothing"
            );
            assert_eq!(
                without_block(&added, &block).unwrap(),
                *original,
                "{}",
                String::from_utf8_lossy(original)
            );
        }
    }

    #[test]
    fn removes_the_block_wherever_the_user_moved_it() {
        let block = block();
        let middle = format!("before\n{block}\nafter\n");
        assert_eq!(
            without_block(middle.as_bytes(), &block).unwrap(),
            b"before\nafter\n"
        );
        let first = format!("{block}\nafter");
        assert_eq!(without_block(first.as_bytes(), &block).unwrap(), b"after");
        let twice = format!("{block}\nx\n{block}\n");
        assert_eq!(without_block(twice.as_bytes(), &block).unwrap(), b"x\n");
    }

    #[test]
    fn only_whole_unchanged_blocks_count() {
        let block = block();
        let indented = format!("  {block}\n");
        assert_eq!(find_block(indented.as_bytes(), &block), None);
        let edited = block.replace(".local/bin", ".local/bin2");
        assert_eq!(find_block(edited.as_bytes(), &block), None);
        assert_eq!(without_block(b"unrelated\n", &block), None);
    }
}
