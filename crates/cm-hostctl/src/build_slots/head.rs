//! The few words of a command that others see in the build queue: its first build step, with
//! anything that looks secret masked.

use cm_model::heavy_command::{self, Syntax};
use cm_model::redact::{Counts, Known, Scrubber};

const MAX_CHARS: usize = 80;
/// Flags whose next word is a secret.
const SECRET_FLAGS: &[&str] = &[
    "--access-token",
    "--api-key",
    "--apikey",
    "--auth",
    "--client-secret",
    "--key",
    "--passphrase",
    "--password",
    "--secret",
    "--token",
];

pub(crate) fn command_head(script: &str) -> String {
    let syntax = if cfg!(windows) {
        Syntax::PowerShell
    } else {
        Syntax::Posix
    };
    let steps: Vec<&str> = script
        .split(['\n', ';'])
        .flat_map(|line| line.split("&&"))
        .flat_map(|step| step.split("||"))
        .map(str::trim)
        .filter(|step| !step.is_empty() && !step.starts_with('#'))
        .collect();
    let step = steps
        .iter()
        .find(|step| heavy_command::is_heavy(step, syntax))
        .or_else(|| steps.first())
        .copied()
        .unwrap_or_default();
    let mut words = Vec::new();
    let mut is_secret = false;
    for word in step
        .split_whitespace()
        .skip_while(|word| *word == "env" || is_assignment(word))
    {
        words.push(if is_secret { "<secret>" } else { word });
        is_secret = SECRET_FLAGS.contains(&word);
    }
    let line = Scrubber::new(&Known::default(), 4 * MAX_CHARS)
        .line(&words.join(" "), &mut Counts::default());
    let head: String = line.chars().take(MAX_CHARS).collect();
    if head.len() < line.len() {
        format!("{head}…")
    } else {
        head
    }
}

/// `NAME=value` before a command sets its environment.
fn is_assignment(word: &str) -> bool {
    word.split_once('=').is_some_and(|(name, _)| {
        !name.is_empty()
            && name
                .chars()
                .all(|next| next.is_ascii_alphanumeric() || next == '_')
    })
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn shows_the_build_step_without_secrets() {
        assert_eq!(
            command_head("cd app && NODE_ENV=test pnpm run build 2>&1 | tail -5"),
            "pnpm run build 2>&1 | tail -5"
        );
        assert_eq!(
            command_head("# release\nexport X=1; cargo test -p cm-daemon"),
            "cargo test -p cm-daemon"
        );
        assert_eq!(
            command_head("npm install --token abc123"),
            "npm install --token <secret>"
        );
        let hidden = command_head("npm ci --registry https://me:hunter2@example.test/");
        assert!(!hidden.contains("hunter2"), "{hidden}");
        assert!(
            command_head(&format!("make {}", "x".repeat(200)))
                .chars()
                .count()
                <= MAX_CHARS + 1
        );
        assert_eq!(command_head(""), "");
    }
}
