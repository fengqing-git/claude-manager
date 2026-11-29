use crate::CommandError;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeSignature {
    pub is_adhoc: bool,
    pub entitlements: BTreeMap<String, Option<bool>>,
}
#[derive(Debug, thiserror::Error)]
pub enum SignatureError {
    #[error("{} is not signed",.0.display())]
    NotSigned(PathBuf),
    #[error("could not read the signature of {}",.0.display())]
    Unreadable(PathBuf),
    #[error(transparent)]
    Run(#[from] CommandError),
    #[error("macOS code signatures and entitlements are not available on Windows")]
    Unsupported,
}
pub fn code_signature(
    _program: &Path,
    _timeout: Duration,
) -> Result<CodeSignature, SignatureError> {
    Err(SignatureError::Unsupported)
}
