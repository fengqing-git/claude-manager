use std::io::{self, BufRead, IsTerminal, Read, Write};

use secrecy::SecretString;
use zeroize::Zeroizing;

/// Room for any secret typed, so reading one never moves it and leaves copies behind.
const SECRET_CAPACITY: usize = 4096;

/// Asks on stderr and reads one line from stdin, without the line break.
pub(crate) fn prompt_line(question: &str) -> io::Result<String> {
    ask(question)?;
    read_line()
}

fn ask(question: &str) -> io::Result<()> {
    let mut stderr = io::stderr();
    write!(stderr, "{question}")?;
    stderr.flush()
}

/// A yes-or-no question; pressing Return gives `default`.
pub(crate) fn confirm(question: &str, default: bool) -> io::Result<bool> {
    let answer = prompt_line(question)?;
    Ok(is_yes(&answer, default))
}

pub(super) fn is_yes(answer: &str, default: bool) -> bool {
    match answer.trim().to_lowercase().as_str() {
        "" => default,
        "y" | "yes" | "是" | "好" => true,
        _ => false,
    }
}

/// Reads a secret without showing it. Without a terminal, reads a line from stdin silently.
/// Returns `None` when the user pressed Ctrl-C.
pub(crate) async fn read_secret(question: String) -> io::Result<Option<SecretString>> {
    if !io::stdin().is_terminal() {
        return tokio::task::spawn_blocking(read_secret_line)
            .await
            .map_err(io::Error::other)?
            .map(Some);
    }
    read_hidden(question, read_secret_line).await
}

/// Reads secret text from the terminal without showing it, a line at a time while
/// `is_unfinished` says the text so far needs more, and never more than `limit` + 1 bytes.
/// Returns `None` when the user pressed Ctrl-C.
pub(crate) async fn read_secret_lines(
    question: String,
    limit: usize,
    is_unfinished: fn(&[u8]) -> bool,
) -> io::Result<Option<Zeroizing<Vec<u8>>>> {
    read_hidden(question, move || {
        // Room for everything read, so the text is never moved and copied.
        let mut text = Zeroizing::new(Vec::with_capacity(limit + 1));
        let mut input = io::stdin().lock().take(limit as u64 + 1);
        while input.read_until(b'\n', &mut text)? > 0 && is_unfinished(&text) {}
        Ok(text)
    })
    .await
}

async fn read_hidden<T: Send + 'static>(
    question: String,
    read: impl FnOnce() -> io::Result<T> + Send + 'static,
) -> io::Result<Option<T>> {
    let hidden = super::secret_echo::HiddenEcho::begin()?;
    let reading = tokio::task::spawn_blocking(move || {
        ask(&question)?;
        read()
    });
    let outcome = tokio::select! {
        text = reading => Some(text),
        _ = tokio::signal::ctrl_c() => None,
    };
    drop(hidden);
    match outcome {
        Some(text) => text.map_err(io::Error::other)?.map(Some),
        None => {
            eprintln!();
            Ok(None)
        }
    }
}

/// Like [`read_line`], in memory that is wiped afterwards.
fn read_secret_line() -> io::Result<SecretString> {
    let mut line = Zeroizing::new(String::with_capacity(SECRET_CAPACITY));
    io::stdin().lock().read_line(&mut line)?;
    Ok(SecretString::from(line.trim_end_matches(['\n', '\r'])))
}

fn read_line() -> io::Result<String> {
    let mut line = String::new();
    io::stdin().lock().read_line(&mut line)?;
    let trimmed = line.trim_end_matches(['\n', '\r']).len();
    line.truncate(trimmed);
    Ok(line)
}
