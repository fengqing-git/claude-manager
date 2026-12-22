//! Checks of what a program is started with.

const MAX_NAME_CHARS: usize = 100;
/// As long as a card's or a task's may be.
const MAX_CLI_MODEL_CHARS: usize = 128;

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

/// A model as a catalog CLI names it, which adds a provider and variants: `openai/gpt-5.6`,
/// `openrouter/deepseek/deepseek-v4:free`, `vertex/claude-opus-5-6@20260812`. It is typed by a
/// person or a lead, so it may only become one argument that is never an option: it begins with
/// a letter or a digit and has nothing a shell or Command Prompt acts on.
pub(super) fn cli_model(text: &str) -> Result<String, String> {
    let is_valid = text.len() <= MAX_CLI_MODEL_CHARS
        && text.starts_with(|first: char| first.is_ascii_alphanumeric())
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._:-[]/@+~=,".contains(&byte));
    is_valid.then(|| text.to_owned()).ok_or_else(|| {
        format!(
            "a model begins with a letter or a digit and has only letters, digits and \
             . _ : - [ ] / @ + ~ = , up to {MAX_CLI_MODEL_CHARS} characters"
        )
    })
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

    #[test]
    fn a_catalog_clis_model_is_one_plain_argument() {
        for good in [
            "sonnet",
            "anthropic/claude-opus-5-6",
            "openrouter/deepseek/deepseek-v4:free",
            "vertex/claude-opus-5-6@20260812",
            "gpt-5.6[context=1m,effort=high]",
            "custom:My-Model+1-0",
            "7b",
        ] {
            assert_eq!(cli_model(good).as_deref(), Ok(good));
        }
        for bad in [
            "",
            "-m",
            "--yolo",
            "/etc/passwd",
            "two words",
            "a\nb",
            "a\0b",
            "$(id)",
            "a`id`",
            "a;b",
            "a&b",
            "a|b",
            "a>b",
            "%PATH%",
            "a^b",
            "a!b",
            "a\"b",
            "a'b",
            "a\\b",
            "模型",
        ] {
            assert!(cli_model(bad).is_err(), "{bad:?}");
        }
        assert!(cli_model(&"x".repeat(128)).is_ok());
        assert!(cli_model(&"x".repeat(129)).is_err());
    }
}
