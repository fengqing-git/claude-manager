//! The short `detail` the app shows for a plugin that failed: what failed, and the last line
//! or two of the script's output, at most [`MAX_DETAIL`] characters.

const MAX_DETAIL: usize = 300;
const TAIL_LINES: usize = 2;

/// A script's failure: `install.sh exited with 1: <last lines>`.
pub(crate) fn script(script: &str, exit_code: Option<i32>, output: &str) -> String {
    let head = match exit_code {
        Some(code) => format!("{script} exited with {code}"),
        None => format!("{script} did not finish"),
    };
    let tail = last_lines(output);
    if tail.is_empty() {
        return short(&head);
    }
    let room = MAX_DETAIL.saturating_sub(head.chars().count() + 2);
    let count = tail.chars().count();
    let tail = if count > room {
        let kept: String = tail.chars().skip(count - room + 1).collect();
        format!("…{kept}")
    } else {
        tail
    };
    short(&format!("{head}: {tail}"))
}

/// `text` without control characters, cut to [`MAX_DETAIL`] characters.
pub(crate) fn short(text: &str) -> String {
    let clean = plain(text);
    if clean.chars().count() <= MAX_DETAIL {
        return clean;
    }
    let mut cut: String = clean.chars().take(MAX_DETAIL - 1).collect();
    cut.push('…');
    cut
}

/// The last non-empty lines, joined by a space.
fn last_lines(output: &str) -> String {
    let plain = plain_lines(output);
    let lines: Vec<&str> = plain
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    lines[lines.len().saturating_sub(TAIL_LINES)..].join(" ")
}

/// Terminal escapes and other control characters dropped; line breaks kept.
fn plain_lines(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(character) = chars.next() {
        match character {
            '\u{1b}' => {
                if chars.peek() == Some(&'[') {
                    chars.next();
                    for next in chars.by_ref() {
                        if ('\u{40}'..='\u{7e}').contains(&next) {
                            break;
                        }
                    }
                }
            }
            '\n' => out.push('\n'),
            '\r' | '\t' => out.push(' '),
            other if other.is_control() => {}
            other => out.push(other),
        }
    }
    out
}

fn plain(text: &str) -> String {
    plain_lines(text)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_the_exit_code_and_the_last_two_lines() {
        let output = "step 1\nstep 2\n\n\x1b[31merror: no systemd\x1b[0m\r\nbye\n";
        assert_eq!(
            script("install.sh", Some(1), output),
            "install.sh exited with 1: error: no systemd bye"
        );
        assert_eq!(
            script("install.sh", Some(2), ""),
            "install.sh exited with 2"
        );
        assert_eq!(
            script("uninstall.sh", None, "killed\n"),
            "uninstall.sh did not finish: killed"
        );
    }

    #[test]
    fn keeps_the_end_of_long_output_within_300_characters() {
        let line = format!("{}END", "x".repeat(1000));
        let detail = script("install.sh", Some(1), &line);
        assert_eq!(detail.chars().count(), MAX_DETAIL);
        assert!(detail.starts_with("install.sh exited with 1: …"));
        assert!(detail.ends_with("END"));
        let wide = "界".repeat(400);
        assert_eq!(short(&wide).chars().count(), MAX_DETAIL);
        assert_eq!(short("a\u{7}b\n c"), "ab c");
    }
}
