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
    /// These rules, also protecting `folders`: canonical already, and not looked at, because
    /// the disk they are on may be asleep or away.
    #[must_use]
    pub(crate) fn with_protected(self, folders: &[PathBuf]) -> Self {
        Self {
            rules: self.rules.with_protected(folders.iter().cloned()),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn added_folders_are_protected_without_being_resolved() {
        let away = PathBuf::from(r"E:\Claude Manager Linux");
        let rules = FolderRules::default().with_protected(std::slice::from_ref(&away));
        assert_eq!(rules.protected(), std::slice::from_ref(&away));
        for path in [away.clone(), away.join("x")] {
            assert!(matches!(rules.check(&path), Err(Rejection::Protected)));
        }
        assert!(rules.check(Path::new(r"E:\")).is_ok());
    }
}
