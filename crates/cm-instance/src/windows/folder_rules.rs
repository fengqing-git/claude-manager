//! The same Windows folder policy the daemon enforces.
use crate::project_path::Rejection;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub(crate) struct FolderRules {
    rules: cm_platform::FolderRules,
}
impl Default for FolderRules {
    fn default() -> Self {
        Self::new(&[])
    }
}
impl FolderRules {
    /// `protected` comes from the daemon: its data and log folder and the folder holding the
    /// `claudeN` commands. Each is kept as given and in its canonical spelling.
    pub(crate) fn new(protected: &[PathBuf]) -> Self {
        let protected: Vec<PathBuf> = protected
            .iter()
            .filter(|path| path.is_absolute())
            .flat_map(|path| {
                let canonical = cm_platform::inspect_folder(path)
                    .ok()
                    .map(|found| PathBuf::from(found.path));
                std::iter::once(path.clone()).chain(canonical)
            })
            .collect();
        // The home folder plays no part in what may be shared.
        Self {
            rules: cm_platform::FolderRules::new(PathBuf::new(), protected),
        }
    }
    /// The folders Linux must never see, also inside a shared folder.
    pub(crate) fn protected(&self) -> &[PathBuf] {
        self.rules.protected()
    }
    pub(crate) fn check(&self, path: &Path) -> Result<(), Rejection> {
        use cm_platform::FolderRuleViolation as V;
        self.rules
            .check(path.to_str().ok_or(Rejection::NotUtf8)?)
            .map_err(|error| match error {
                V::ControlCharacter => Rejection::ControlCharacter,
                V::OwnFolder(_) => Rejection::Protected,
                V::NotCanonical => Rejection::NoLinuxPath,
            })
    }
}
