//! Whether this run of the program is a linked window, from its arguments.

use std::ffi::OsString;

pub(super) const FLAG: &str = "--linked-window";
const ID_DIGITS: usize = 32;

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Asked {
    /// The app itself.
    Nothing,
    /// A linked window, by its id.
    Window(String),
    /// Not quite one: nothing opens.
    Malformed,
}

/// Reads `args`, the program's own name first. Only the flag and an id, and nothing else.
pub(crate) fn asked(args: impl IntoIterator<Item = OsString>) -> Asked {
    let args: Vec<OsString> = args.into_iter().skip(1).collect();
    if !args.iter().any(|arg| arg == FLAG) {
        return Asked::Nothing;
    }
    match args.as_slice() {
        [flag, id] if flag == FLAG => match id.to_str() {
            Some(id) if is_window_id(id) => Asked::Window(id.to_owned()),
            _ => Asked::Malformed,
        },
        _ => Asked::Malformed,
    }
}

/// An id the daemon gives a plugin's window.
pub(crate) fn is_window_id(id: &str) -> bool {
    id.len() == ID_DIGITS
        && id
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(args: &[&str]) -> Asked {
        let program = ["claude-manager"];
        asked(program.iter().chain(args).map(OsString::from))
    }

    #[test]
    fn only_the_flag_with_an_id_is_a_linked_window() {
        let id = "5f0c8a527c1e4b0e9a562d4c1f7b9e10";
        assert_eq!(read(&[FLAG, id]), Asked::Window(id.to_owned()));
        for nothing in [
            &[][..],
            &["--login-item"],
            &["--linked-windows", id],
            &[id],
            &["-psn_0_1"],
        ] {
            assert_eq!(read(nothing), Asked::Nothing, "{nothing:?}");
        }
        let long = format!("{id}0");
        for malformed in [
            &[FLAG][..],
            &[FLAG, ""],
            &[FLAG, &id[1..]],
            &[FLAG, &long],
            &[FLAG, "5F0C8A527C1E4B0E9A562D4C1F7B9E10"],
            &[FLAG, "../../../../../../../../tmp/some."],
            &[id, FLAG],
            &[FLAG, id, "--socket=/tmp/elsewhere"],
            &["--login-item", FLAG, id],
            &[FLAG, FLAG],
        ] {
            assert_eq!(read(malformed), Asked::Malformed, "{malformed:?}");
        }
    }
}
