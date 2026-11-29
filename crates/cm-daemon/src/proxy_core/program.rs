//! Where the bundled proxy engine is: Xray-core's `xray` next to this program, or
//! `$CM_PROXY_CORE` outside the installed app.

use std::path::PathBuf;

#[cfg(windows)]
const NAME: &str = "xray.exe";
#[cfg(not(windows))]
const NAME: &str = "xray";

/// Which program cores run.
#[derive(Debug, Clone)]
pub(crate) enum Program {
    /// The bundled one, looked up at every launch.
    Bundled,
    /// A given file, for tests.
    #[cfg_attr(not(test), allow(dead_code))]
    At(PathBuf),
}

impl Program {
    pub(crate) fn find(&self) -> Option<PathBuf> {
        match self {
            Self::Bundled => find(),
            Self::At(path) => path.is_file().then(|| path.clone()),
        }
    }
}

/// The bundled proxy engine, when it is in place.
pub(crate) fn find() -> Option<PathBuf> {
    if let Some(path) = cm_platform::env_override(cm_platform::EnvOverride::ProxyCore)
        .filter(|path| !path.is_empty())
    {
        let path = PathBuf::from(path);
        return path.is_file().then_some(path);
    }
    let current = std::env::current_exe().ok()?;
    let current = std::fs::canonicalize(&current)
        .map(|path| cm_platform::without_verbatim_prefix(&path))
        .unwrap_or(current);
    let path = current.parent()?.join(NAME);
    path.is_file().then_some(path)
}
