//! The words of a generated TypeScript file.

use std::fmt;

use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Token {
    Word(String),
    /// Between double quotes.
    Text(String),
    /// A `/** … */` comment's lines, without the stars before them.
    Docs(String),
    Mark(char),
}

impl fmt::Display for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Word(word) => write!(f, "'{word}'"),
            Self::Text(text) => write!(f, "{text:?}"),
            Self::Docs(_) => f.write_str("a comment"),
            Self::Mark(mark) => write!(f, "'{mark}'"),
        }
    }
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum TokenError {
    #[error("a comment is not closed")]
    OpenComment,
    #[error("a text is not closed")]
    OpenText,
    #[error("{0:?} is not a character ts-rs writes outside of comments and texts")]
    Character(char),
}

pub fn tokens(text: &str) -> Result<Vec<Token>, TokenError> {
    let mut tokens = Vec::new();
    let mut rest = text;
    while let Some(next) = rest.chars().next() {
        if next.is_whitespace() {
            rest = rest.trim_start();
        } else if let Some(line) = rest.strip_prefix("//") {
            rest = line.split_once('\n').map_or("", |(_, after)| after);
        } else if let Some(comment) = rest.strip_prefix("/**") {
            let (inside, after) = comment.split_once("*/").ok_or(TokenError::OpenComment)?;
            tokens.push(Token::Docs(docs(inside)));
            rest = after;
        } else if let Some(text) = rest.strip_prefix('"') {
            let (inside, after) = text.split_once('"').ok_or(TokenError::OpenText)?;
            tokens.push(Token::Text(inside.to_owned()));
            rest = after;
        } else if next.is_alphabetic() || next == '_' {
            let end = rest
                .find(|c: char| !c.is_alphanumeric() && c != '_')
                .unwrap_or(rest.len());
            tokens.push(Token::Word(rest[..end].to_owned()));
            rest = &rest[end..];
        } else if "{}[]()<>:;,?|&=".contains(next) {
            tokens.push(Token::Mark(next));
            rest = &rest[next.len_utf8()..];
        } else {
            return Err(TokenError::Character(next));
        }
    }
    Ok(tokens)
}

fn docs(comment: &str) -> String {
    let lines: Vec<&str> = comment
        .lines()
        .map(|line| {
            let line = line.trim_start();
            let line = line.strip_prefix('*').unwrap_or(line);
            line.strip_prefix(' ').unwrap_or(line).trim_end()
        })
        .collect();
    lines.join("\n").trim_matches('\n').to_owned()
}
