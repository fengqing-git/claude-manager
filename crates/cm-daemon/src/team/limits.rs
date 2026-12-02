//! Checks of what a program is started with.

const MAX_NAME_CHARS: usize = 100;

/// A model name or alias such as `opus`, `sonnet[1m]` or `claude-opus-4-1`.
pub(super) fn model(text: &str) -> Result<String, String> {
    let is_valid = !text.is_empty()
        && text.len() <= MAX_NAME_CHARS
        && !text.starts_with('-')
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._:-[]".contains(&byte));
    is_valid
        .then(|| text.to_owned())
        .ok_or_else(|| "model is not a model name".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn models_never_become_command_line_flags() {
        for good in [
            "opus",
            "sonnet[1m]",
            "claude-opus-4-1",
            "us.anthropic.claude:1",
        ] {
            assert!(model(good).is_ok(), "{good}");
        }
        for bad in ["--dangerous", "op us", "a;b", ""] {
            assert!(model(bad).is_err(), "{bad}");
        }
    }
}
