use std::fmt;

/// Why the browser stopped delivering a connection's messages, for the log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Ending {
    /// The client fell behind the browser by this much; the budget bounds the daemon's memory.
    Overflow { packets: usize, bytes: usize },
    /// The browser ended the connection and said why.
    Detached(Reason),
    /// The browser sent data for it that could not be read.
    Invalid,
    /// The browser's control channel closed, usually because the browser closed.
    Closed,
}

impl fmt::Display for Ending {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Overflow { packets, bytes } => write!(
                formatter,
                "the client fell behind the browser ({packets} messages, {bytes} bytes waiting)"
            ),
            Self::Detached(reason) => write!(formatter, "the browser detached it ({reason})"),
            Self::Invalid => formatter.write_str("the browser sent data that could not be read"),
            Self::Closed => formatter.write_str("the browser's DevTools channel closed"),
        }
    }
}

/// A reason word from the browser's detach notice, kept only when it looks like one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Reason(String);

impl Reason {
    pub(super) fn parse(text: &str) -> Self {
        let is_word = (1..=32).contains(&text.len())
            && text
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte == b'_');
        Self(if is_word { text } else { "unrecognized" }.to_owned())
    }

    #[cfg(test)]
    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Reason {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}
