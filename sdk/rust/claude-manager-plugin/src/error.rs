use std::error::Error as StdError;
use std::fmt;
use std::time::Duration;

use crate::{ApiError, ErrorCode};

/// What a plugin's own functions fail with: any error, kept as it is.
///
/// `?` turns every error type into it, [`ApiError`] included, and [`Error::msg`] makes one from
/// text. When `start` fails, the app ends the plugin and writes the error in the plugin's log.
pub struct Error(Box<dyn StdError + 'static>);

pub type Result<T, E = Error> = std::result::Result<T, E>;

impl Error {
    pub fn msg(message: impl fmt::Display) -> Self {
        Self(Box::new(Message(message.to_string())))
    }

    /// The call into the app that failed, if that is what this is.
    pub fn api(&self) -> Option<&ApiError> {
        self.0.downcast_ref()
    }

    pub fn downcast_ref<E: StdError + 'static>(&self) -> Option<&E> {
        self.0.downcast_ref()
    }
}

impl<E: StdError + 'static> From<E> for Error {
    fn from(error: E) -> Self {
        Self(Box::new(error))
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.api() {
            Some(api) => write_api_error(api, f)?,
            None => write!(f, "{}", self.0)?,
        }
        let mut source = self.0.source();
        while let Some(error) = source {
            write!(f, ": {error}")?;
            source = error.source();
        }
        Ok(())
    }
}

impl fmt::Debug for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

#[derive(Debug)]
struct Message(String);

impl fmt::Display for Message {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl StdError for Message {}

fn write_api_error(error: &ApiError, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    write!(f, "{}", error.message)?;
    match &error.app_code {
        Some(code) => write!(f, " ({}, {code})", error.code.name()),
        None => write!(f, " ({})", error.code.name()),
    }
}

impl ErrorCode {
    /// As the API's docs write it, such as `not-found`.
    pub fn name(self) -> &'static str {
        match self {
            Self::Denied => "denied",
            Self::NotFound => "not-found",
            Self::Invalid => "invalid",
            Self::RateLimited => "rate-limited",
            Self::Unavailable => "unavailable",
            Self::Internal => "internal",
        }
    }
}

impl ApiError {
    /// What the app's code leaves open, by name, such as `reason` or `field`.
    pub fn param(&self, name: &str) -> Option<&str> {
        self.params
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    /// How long to wait before trying again, when the code is `rate-limited`.
    pub fn retry_after(&self) -> Option<Duration> {
        self.retry_after_ms.map(Duration::from_millis)
    }
}
