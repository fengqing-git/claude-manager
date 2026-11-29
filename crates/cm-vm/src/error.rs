use std::io;
use std::path::PathBuf;
use std::time::Duration;

/// Failures of a hypervisor backend or a running VM.
#[derive(Debug, thiserror::Error)]
pub enum VmError {
    #[error("invalid VM specification: {0}")]
    InvalidSpec(String),

    #[error("{0} is not supported by this hypervisor")]
    Unsupported(&'static str),

    #[error("the VM helper was not found (looked in {searched:?})")]
    HelperNotFound { searched: Vec<PathBuf> },

    #[error("the VM helper speaks protocol {found}, expected {expected}")]
    ProtocolMismatch { expected: u32, found: u32 },

    #[error("the VM helper rejected the configuration: {0}")]
    ConfigRejected(String),

    #[error("the VM failed to start: {0}")]
    StartFailed(String),

    /// The Windows runtime service refused to start Linux at a fixed public `stage`. `reason`
    /// names a cause the user can act on, such as company policy blocking the helper account.
    #[error("the VM failed to start: runtime service rejected {stage}")]
    RuntimeRejected {
        stage: &'static str,
        reason: Option<&'static str>,
    },

    #[error("{operation} failed: {message}")]
    OperationFailed {
        operation: &'static str,
        message: String,
    },

    #[error("cannot reach guest port {port}: {message}")]
    GuestConnect { port: u32, message: String },

    #[error("the VM helper did not answer {operation} within {timeout:?}")]
    Timeout {
        operation: &'static str,
        timeout: Duration,
    },

    #[error("the control channel to the VM helper is closed")]
    ChannelClosed,

    #[error("the VM helper broke the control protocol: {0}")]
    Protocol(String),

    #[error("I/O error while {context}")]
    Io {
        context: &'static str,
        #[source]
        source: io::Error,
    },
}

impl VmError {
    pub(crate) fn io(context: &'static str) -> impl FnOnce(io::Error) -> Self {
        move |source| Self::Io { context, source }
    }

    /// Why starting failed in terms the app explains, when it knows one.
    pub fn reason(&self) -> Option<&'static str> {
        match self {
            Self::RuntimeRejected { reason, .. } => *reason,
            _ => None,
        }
    }
}
