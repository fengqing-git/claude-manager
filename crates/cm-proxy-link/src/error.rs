/// Why a link or fragment was refused. Never carries any part of the input's values: links
/// hold passwords, UUIDs and keys, and these errors travel to clients and logs.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LinkError {
    #[error("the proxy link is empty")]
    Empty,
    #[error("the proxy link is too long")]
    TooLong,
    #[error("the proxy link could not be read")]
    Malformed,
    #[error("this kind of proxy link is not supported: {0}")]
    UnsupportedScheme(String),
    #[error("the proxy link has an unsupported setting: {0}")]
    UnsupportedOption(String),
    #[error("the proxy link is missing: {0}")]
    Missing(&'static str),
    #[error("the proxy link has an invalid {0}")]
    Invalid(&'static str),
    #[error("the proxy server address is not valid")]
    Host,
    #[error("the proxy server port is not valid")]
    Port,
    #[error("the proxy user name and password must each be 1 to 255 bytes")]
    Credentials,
    #[error("the proxy configuration is not allowed: {0}")]
    Forbidden(String),
    /// The setting whose value is written as `env:NAME`.
    #[error("the proxy configuration takes a value from the environment: {0}")]
    Environment(&'static str),
    /// The `type` of a mask in `finalmask`.
    #[error("the proxy configuration has a mask that is not allowed: {0}")]
    Mask(&'static str),
    /// Under names that Xray takes for the same one, such as `address` and `Address`.
    #[error("the proxy configuration gives a setting twice: {0}")]
    Repeated(String),
}

impl LinkError {
    pub(crate) fn unsupported(name: &str) -> Self {
        Self::UnsupportedOption(name.to_owned())
    }

    pub(crate) fn forbidden(name: &str) -> Self {
        Self::Forbidden(name.to_owned())
    }

    /// The setting that has to go, when the fragment is refused for one.
    pub fn forbidden_setting(&self) -> Option<&str> {
        match self {
            // Anything else refused is described in words, such as "hop loop".
            Self::Forbidden(name) if !name.contains(' ') => Some(name),
            _ => None,
        }
    }
}

/// A key from the input, repeated in an error only when it is one of `known`: any other
/// key could be a pasted secret.
pub(crate) fn known_name(name: &str, known: &[&'static str]) -> String {
    known
        .iter()
        .find(|known| **known == name)
        .map_or("an unknown field", |known| known)
        .to_owned()
}

/// Top-level keys of an Xray config.
pub(crate) const CONFIG_KEYS: &[&str] = &[
    "log",
    "dns",
    "inbounds",
    "outbounds",
    "routing",
    "policy",
    "api",
    "stats",
    "reverse",
    "fakeDns",
    "observatory",
    "burstObservatory",
    "transport",
];
