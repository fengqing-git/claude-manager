//! What a terminal says by itself when a program asks it something: where the cursor is, which
//! terminal it is, its colors. It reaches the session as input, like what the person types.
//!
//! Only whole answers in the common forms are told apart, the ones that begin with `ESC`: the
//! app's terminal sends no one-byte codes. Everything else counts as the person's: mouse and
//! focus reports, half an answer (terminals write theirs in one go, so that is rare), and
//! whatever could be either.

const ESC: u8 = 0x1b;
const BEL: u8 = 0x07;

/// How the answers in a DCS string begin: the terminal's name and version, its unit, then a
/// setting and a capability, each known or not.
const REPORTS: [&str; 6] = [">|", "!|", "1$r", "0$r", "1+r", "0+r"];

/// Whether `input` is answers and nothing else.
pub(super) fn is_only_answers(input: &[u8]) -> bool {
    let mut rest = input;
    while let Some(after) = after_answer(rest) {
        if after.is_empty() {
            return true;
        }
        rest = after;
    }
    false
}

/// What comes after the answer `input` begins with; `None` when it begins with none.
fn after_answer(input: &[u8]) -> Option<&[u8]> {
    let (is_answer, after) = match input {
        [ESC, b'[', rest @ ..] => {
            let (text, last, after) = sequence(rest)?;
            (is_state(text, last), after)
        }
        [ESC, b']', rest @ ..] => {
            let (text, after) = string(rest)?;
            (is_color(text), after)
        }
        [ESC, b'P', rest @ ..] => {
            let (text, after) = string(rest)?;
            (REPORTS.iter().any(|&start| text.starts_with(start)), after)
        }
        _ => return None,
    };
    is_answer.then_some(after)
}

/// A CSI sequence: its text, the byte that ends it, and what comes after.
fn sequence(input: &[u8]) -> Option<(&str, u8, &[u8])> {
    let end = input
        .iter()
        .position(|byte| !(b' '..=b'?').contains(byte))?;
    let text = std::str::from_utf8(&input[..end]).ok()?;
    Some((text, input[end], &input[end + 1..]))
}

/// The text of an OSC or DCS string, which `ESC \` or BEL ends, and what comes after.
fn string(input: &[u8]) -> Option<(&str, &[u8])> {
    let end = input.iter().position(|&byte| matches!(byte, ESC | BEL))?;
    let after = match &input[end..] {
        [BEL, after @ ..] | [ESC, b'\\', after @ ..] => after,
        _ => return None,
    };
    Some((std::str::from_utf8(&input[..end]).ok()?, after))
}

/// Whether a CSI sequence is one that terminals answer with.
fn is_state(text: &str, last: u8) -> bool {
    let private = text.strip_prefix('?');
    match last {
        // Where the cursor is.
        b'R' => private.map_or_else(|| is_position(text), are_numbers),
        // Its status, or its color scheme.
        b'n' => text == "0" || private.is_some_and(are_numbers),
        // Which terminal it is.
        b'c' => text.strip_prefix(['?', '>', '=']).is_some_and(are_numbers),
        // Whether a mode is on.
        b'y' => private
            .unwrap_or(text)
            .strip_suffix('$')
            .is_some_and(are_numbers),
        // The size of its window, or of a character.
        b't' => are_numbers(text),
        // How it sends keys. A key sent that way has no `?`.
        b'u' => private.is_some_and(are_numbers),
        _ => false,
    }
}

/// `row;column`. Shift+F3 comes in the same form, as does F3 with other modifiers: `1;` and a
/// number from 2 to 16. That near the top left corner it counts as the key.
fn is_position(text: &str) -> bool {
    let Some((row, column)) = text.split_once(';') else {
        return false;
    };
    let is_key = row == "1"
        && column
            .parse::<u8>()
            .is_ok_and(|modifiers| (2..=16).contains(&modifiers));
    is_number(row) && is_number(column) && !is_key
}

/// `10;rgb:…` and the like for the text, the background, the cursor and the selection, or
/// `4;<number>;rgb:…` for one of the palette.
fn is_color(text: &str) -> bool {
    let Some((which, color)) = text.rsplit_once(';') else {
        return false;
    };
    let is_known = matches!(which, "10" | "11" | "12" | "17" | "19")
        || which.strip_prefix("4;").is_some_and(is_number);
    let parts = color
        .strip_prefix("rgb:")
        .or_else(|| color.strip_prefix("rgba:"));
    is_known && parts.is_some_and(|parts| parts.split('/').all(is_hexadecimal))
}

/// Numbers with `;` between them, and after the last one in what some terminals send.
fn are_numbers(text: &str) -> bool {
    let text = text.strip_suffix(';').unwrap_or(text);
    text.split(';').all(is_number)
}

fn is_number(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}

fn is_hexadecimal(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANSWERS: &[&str] = &[
        // The cursor; as DEC asks for it, and with its page.
        "\x1b[24;80R",
        "\x1b[?24;80R",
        "\x1b[?24;80;1R",
        // All is well; a printer not ready; a dark color scheme.
        "\x1b[0n",
        "\x1b[?11n",
        "\x1b[?997;1n",
        // Which terminal: its features, its version, its unit, its name.
        "\x1b[?1;2c",
        "\x1b[?62;c",
        "\x1b[>0;276;0c",
        "\x1b[=0c",
        "\x1bP!|00000000\x1b\\",
        "\x1bP>|XTerm(390)\x1b\\",
        // Modes, settings and capabilities.
        "\x1b[?2026;2$y",
        "\x1b[4;2$y",
        "\x1bP1$r2 q\x1b\\",
        "\x1bP0$r\x1b\\",
        "\x1bP1+r544e=787465726d\x1b\\",
        "\x1bP0+r\x07",
        // Colors.
        "\x1b]4;1;rgb:cdcd/0000/0000\x1b\\",
        "\x1b]10;rgb:ffff/ffff/ffff\x1b\\",
        "\x1b]11;rgb:1e1e/1E1E/1e1e\x07",
        "\x1b]11;rgba:0000/0000/0000/cccc\x07",
        "\x1b]12;rgb:ff/ff/ff\x07",
        "\x1b]17;rgb:3a3a/3d3d/4141\x1b\\",
        "\x1b]19;rgb:ffff/ffff/ffff\x1b\\",
        // The window and a character in pixels, then the window in characters.
        "\x1b[4;600;800t",
        "\x1b[6;17;8t",
        "\x1b[8;24;80t",
        // How keys are sent.
        "\x1b[?1u",
    ];

    #[test]
    fn answers_are_known_alone_or_in_a_row_but_not_among_other_input() {
        for answer in ANSWERS {
            assert!(is_only_answers(answer.as_bytes()), "{answer:?}");
            for mixed in [
                format!("{answer}y"),
                format!("y{answer}"),
                format!("{answer}\x1b[<0;10;5m"),
                format!("{answer}\x1b"),
            ] {
                assert!(!is_only_answers(mixed.as_bytes()), "{mixed:?}");
            }
        }
        assert!(is_only_answers(ANSWERS.concat().as_bytes()));
    }

    #[test]
    fn half_an_answer_counts_as_the_persons() {
        for answer in ANSWERS {
            for at in 1..answer.len() {
                let (start, end) = answer.split_at(at);
                assert!(!is_only_answers(start.as_bytes()), "{start:?}");
                assert!(!is_only_answers(end.as_bytes()), "{end:?}");
            }
        }
    }

    #[test]
    fn a_cursor_where_f3_would_be_counts_as_the_key() {
        for modifiers in 2..=16 {
            let key = format!("\x1b[1;{modifiers}R");
            assert!(!is_only_answers(key.as_bytes()), "{key:?}");
        }
        for elsewhere in ["\x1b[1;1R", "\x1b[1;17R", "\x1b[2;2R", "\x1b[?1;2R"] {
            assert!(is_only_answers(elsewhere.as_bytes()), "{elsewhere:?}");
        }
    }

    #[test]
    fn all_other_input_counts_as_the_persons() {
        for input in [
            "",
            "y",
            "\r",
            "中文",
            // Keys: Escape, Shift+Enter, arrows, F3, F5, Delete, Shift+Tab.
            "\x1b",
            "\x1b\r",
            "\x1b[A",
            "\x1b[1;5C",
            "\x1bOA",
            "\x1bOR",
            "\x1b[R",
            "\x1b[15~",
            "\x1b[3;2~",
            "\x1b[Z",
            // Option with `[`, `]` and a capital P, which is how the answers begin.
            "\x1b[",
            "\x1b]",
            "\x1bP",
            // Keys as kitty's protocol and xterm send them.
            "\x1b[97;5u",
            "\x1b[13;2u",
            "\x1b[27;2;13~",
            // Pastes, one of them of an answer.
            "\x1b[200~hello\x1b[201~",
            "\x1b[200~\x1b[?1;2c\x1b[201~",
            // The mouse: pressed, let go, moved, and in the oldest form. Then the focus.
            "\x1b[<0;10;5M",
            "\x1b[<0;10;5m",
            "\x1b[<35;10;5M",
            "\x1b[M #!",
            "\x1b[I",
            "\x1b[O",
            // Answers left out, and what only looks like one.
            "\x1b_Gi=31;OK\x1b\\",
            "\x1b]52;c;aGk=\x07",
            "\x1b]10;?\x07",
            "\x1b]10;rgb:\x07",
            "\x1bPhello\x1b\\",
            "\x1b[?25h",
            "\x1b[1n",
            "\x1b[c",
            "\x1b[5;+3R",
            "\x1b[5;3;1R",
        ] {
            assert!(!is_only_answers(input.as_bytes()), "{input:?}");
        }
    }
}
