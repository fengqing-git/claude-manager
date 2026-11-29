//! What a run writes to its helper's program: plain text then the end of input, or Claude
//! Code's stream-json with stdin left open for the messages the user sends meanwhile; and how
//! a message's images travel.

use super::attach;
use super::images::Image;
use crate::team::runner::{Doer, Task};

/// What the helper's program reads first.
pub(in crate::team) enum Feed {
    /// Text, then the end of input.
    Text(String),
    /// One stream-json message, and its words as Claude Code repeats them when it takes it;
    /// stdin stays open (`--input-format stream-json`).
    Live { line: String, words: String },
}

/// A stream-json message for Claude Code with `images`: inline when they are small enough,
/// otherwise saved in the worktree and named in the words.
/// Also its words, as Claude Code repeats them when it takes the message.
pub(in crate::team) async fn claude_line(
    task: &Task,
    message: &str,
    text: &str,
    images: &[Image],
) -> (String, String) {
    let (inline, files): (Vec<&Image>, Vec<&Image>) =
        images.iter().partition(|image| attach::is_inline(image));
    let named = saved(task, message, &files).await;
    let words = attach::naming_files(text, &named);
    (attach::claude_message(&words, &inline), words)
}

/// Saves images in the worktree for a helper that opens them itself; their paths as the
/// helper sees them. Images that cannot be saved are left out, with a warning in the log.
pub(in crate::team) async fn saved(task: &Task, message: &str, images: &[&Image]) -> Vec<String> {
    if images.is_empty() {
        return Vec::new();
    }
    let worktree = task.worktree.clone();
    let message = message.to_owned();
    let owned: Vec<Image> = images.iter().map(|image| (*image).clone()).collect();
    let saved = tokio::task::spawn_blocking(move || {
        let images: Vec<&Image> = owned.iter().collect();
        attach::save(&worktree, &message, &images)
    })
    .await;
    match saved {
        Ok(Ok(paths)) => paths
            .iter()
            .map(|path| match task.doer {
                Doer::Account(_) => {
                    crate::team::runner::guest(path).unwrap_or_else(|_| path.display().to_string())
                }
                Doer::Agent(_) => cm_platform::without_verbatim_prefix(path)
                    .display()
                    .to_string(),
            })
            .collect(),
        Ok(Err(error)) => {
            tracing::warn!(error = %crate::errors::Chain(&error), "could not save a message's images in the worktree");
            Vec::new()
        }
        Err(_) => Vec::new(),
    }
}
