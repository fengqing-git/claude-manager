//! Command lines the way the Microsoft C runtime splits them back into arguments.

use crate::platform::PlatformError;

/// `program` followed by `arguments`, each quoted so the child sees them unchanged.
pub(super) fn build(program: &str, arguments: &[String]) -> Result<String, PlatformError> {
    // The program name is parsed by different rules: no escapes, just one quoted run.
    if program.is_empty() || program.contains(['"', '\0']) {
        return Err(PlatformError::Failed(format!(
            "`{program}` is not a usable program path"
        )));
    }
    let mut line = format!("\"{program}\"");
    for argument in arguments {
        line.push(' ');
        append_argument(&mut line, argument)?;
    }
    Ok(line)
}

/// Just the arguments, for APIs that take them apart from the program.
pub(super) fn join(arguments: &[String]) -> Result<String, PlatformError> {
    let mut line = String::new();
    for (index, argument) in arguments.iter().enumerate() {
        if index > 0 {
            line.push(' ');
        }
        append_argument(&mut line, argument)?;
    }
    Ok(line)
}

fn append_argument(line: &mut String, argument: &str) -> Result<(), PlatformError> {
    if argument.contains('\0') {
        return Err(PlatformError::Failed(
            "arguments cannot contain NUL characters".to_owned(),
        ));
    }
    let needs_quotes = argument.is_empty() || argument.contains([' ', '\t', '\n', '\u{b}', '"']);
    if !needs_quotes {
        line.push_str(argument);
        return Ok(());
    }
    line.push('"');
    let mut backslashes = 0usize;
    for character in argument.chars() {
        match character {
            '\\' => backslashes += 1,
            '"' => {
                // Backslashes before a quote are escapes, so double them, then escape it.
                line.extend(std::iter::repeat_n('\\', backslashes * 2 + 1));
                line.push('"');
                backslashes = 0;
            }
            _ => {
                line.extend(std::iter::repeat_n('\\', backslashes));
                line.push(character);
                backslashes = 0;
            }
        }
    }
    // Trailing backslashes sit before our closing quote.
    line.extend(std::iter::repeat_n('\\', backslashes * 2));
    line.push('"');
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_owned()).collect()
    }

    #[test]
    fn leaves_plain_arguments_alone_and_quotes_the_program() {
        assert_eq!(
            build(
                r"C:\Program Files\App\app.exe",
                &strings(&["--flag", "x=1"])
            )
            .unwrap(),
            r#""C:\Program Files\App\app.exe" --flag x=1"#
        );
    }

    #[test]
    fn quotes_spaces_quotes_and_trailing_backslashes() {
        assert_eq!(
            join(&strings(&[
                "a b",
                r#"say "hi""#,
                r"C:\my dir\",
                "",
                r"a\\b"
            ]))
            .unwrap(),
            r#""a b" "say \"hi\"" "C:\my dir\\" "" a\\b"#
        );
        assert_eq!(join(&strings(&[r#"x\"y"#])).unwrap(), r#""x\\\"y""#);
    }

    #[test]
    fn refuses_what_cannot_be_passed_through() {
        assert!(build("", &[]).is_err());
        assert!(build(r#"C:\a"b.exe"#, &[]).is_err());
        assert!(join(&strings(&["a\0b"])).is_err());
    }
}
