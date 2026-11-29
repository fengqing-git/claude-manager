//! POSIX shell quoting for command lines sent to the guest.

/// Quotes `argument` for a POSIX shell: wrapped in single quotes, with each
/// embedded `'` written as `'\''`. Every byte except NUL survives unchanged.
pub fn quote(argument: &str) -> String {
    let mut quoted = String::with_capacity(argument.len() + 2);
    quoted.push('\'');
    for character in argument.chars() {
        if character == '\'' {
            quoted.push_str("'\\''");
        } else {
            quoted.push(character);
        }
    }
    quoted.push('\'');
    quoted
}

/// Joins already-validated arguments into one shell command line.
pub(crate) fn join<'a>(arguments: impl IntoIterator<Item = &'a str>) -> String {
    arguments
        .into_iter()
        .map(quote)
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
#[allow(clippy::disallowed_methods)] // Runs /bin/sh to check the quoting; nothing to leak.
mod tests {
    use std::process::Command;

    use proptest::prelude::*;

    use super::*;

    fn echo_through_shell(argument: &str) -> String {
        let output = Command::new("/bin/sh")
            .arg("-c")
            .arg(format!("printf '%s' {}", quote(argument)))
            .output()
            .unwrap();
        assert!(output.status.success());
        String::from_utf8(output.stdout).unwrap()
    }

    #[test]
    fn quotes_awkward_arguments() {
        for argument in [
            "",
            "plain",
            "it's",
            "'",
            "$HOME `id` $(id)",
            "a\nb",
            "\\",
            "*",
            "-n",
            "é 中文 😀",
        ] {
            assert_eq!(echo_through_shell(argument), argument);
        }
    }

    #[test]
    fn joins_with_spaces() {
        assert_eq!(join(["a", "b c", "d'e"]), r#"'a' 'b c' 'd'\''e'"#);
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(64))]
        #[test]
        fn round_trips_through_sh(argument in "[^\u{0}]{0,40}") {
            prop_assert_eq!(echo_through_shell(&argument), argument);
        }
    }
}
