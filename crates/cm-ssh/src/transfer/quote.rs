//! Quoting for the POSIX shell commands we run on machines.

/// `text` as one single-quoted shell word.
pub(crate) fn quote(text: &str) -> String {
    let mut quoted = String::with_capacity(text.len() + 2);
    quoted.push('\'');
    for character in text.chars() {
        if character == '\'' {
            quoted.push_str("'\\''");
        } else {
            quoted.push(character);
        }
    }
    quoted.push('\'');
    quoted
}

/// A remote path as a shell word: a leading `~/` becomes `"$HOME"/`, the rest is quoted.
pub(crate) fn path_word(path: &str) -> String {
    if path == "~" {
        return "\"$HOME\"".to_owned();
    }
    match path.strip_prefix("~/") {
        Some(rest) => format!("\"$HOME\"/{}", quote(rest)),
        None => quote(path),
    }
}

/// A remote path for SFTP, where relative paths start at the home folder.
pub(crate) fn sftp_path(path: &str) -> String {
    match path {
        "~" => ".".to_owned(),
        _ => path.strip_prefix("~/").unwrap_or(path).to_owned(),
    }
}

/// Runs `script` with POSIX `sh` whatever the login shell is; `args` become `$1`….
pub(crate) fn sh(script: &str, args: &[String]) -> String {
    let mut command = format!("sh -c {} sh", quote(script));
    for arg in args {
        command.push(' ');
        command.push_str(arg);
    }
    command
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_single_quotes_and_expands_only_a_leading_tilde() {
        assert_eq!(quote("a b"), "'a b'");
        assert_eq!(quote("it's"), "'it'\\''s'");
        assert_eq!(path_word("~/x y"), "\"$HOME\"/'x y'");
        assert_eq!(path_word("/a/~/b"), "'/a/~/b'");
        assert_eq!(sftp_path("~/x"), "x");
        assert_eq!(sftp_path("~"), ".");
        assert_eq!(
            sh("echo \"$1\"", &[quote("a")]),
            "sh -c 'echo \"$1\"' sh 'a'"
        );
    }
}
