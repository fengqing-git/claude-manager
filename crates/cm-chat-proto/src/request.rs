use serde::de::DeserializeOwned;
use serde_json::Value;

/// Why the daemon turns a viewer's request away, as `invalid_request`.
#[derive(Debug, thiserror::Error)]
pub enum RequestError {
    #[error("the request is not of the expected shape")]
    Malformed(#[from] serde_json::Error),
    /// A kind or value this daemon does not take, or one the viewer was not given.
    #[error("{0} is not supported")]
    Unsupported(&'static str),
    #[error("{0} is not valid")]
    Invalid(&'static str),
    #[error("{field} is longer than {limit}")]
    TooLong { field: &'static str, limit: usize },
    #[error("{0} holds a control character")]
    ControlCharacter(&'static str),
    /// Text that starts with `/` from a viewer without the `slashCommands` capability.
    #[error("only the desktop sends slash commands")]
    SlashCommand,
    #[error("full access needs confirmDangerous")]
    Unconfirmed,
}

impl RequestError {
    /// The `reason` that goes with `invalid_request`, when the design names one.
    pub fn reason(&self) -> Option<&'static str> {
        match self {
            RequestError::Unsupported(_) | RequestError::SlashCommand => Some("unsupported"),
            _ => None,
        }
    }
}

/// A request a viewer sends: parsed strictly, then checked beyond what its type says.
pub trait ViewerRequest: DeserializeOwned {
    /// Refuses fields that the shared, lenient types inside the request would let through.
    fn check_shape(value: &Value) -> Result<(), serde_json::Error>;
    /// Lengths, characters and values.
    fn validate(&self) -> Result<(), RequestError>;
}

/// Reads one request from a viewer, refusing anything unknown or out of bounds.
pub fn parse_request<T: ViewerRequest>(json: &str) -> Result<T, RequestError> {
    let value: Value = serde_json::from_str(json)?;
    T::check_shape(&value)?;
    let request: T = serde_json::from_value(value)?;
    request.validate()?;
    Ok(request)
}
