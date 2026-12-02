//! The report a task of before the crew left beside its transcript.

use std::io::Read;
use std::path::{Path, PathBuf};

/// Largest report read.
const MAX_FILE_BYTES: u64 = 8 * 1024 * 1024;

fn file(folder: &Path, job: &str) -> PathBuf {
    folder.join(format!("{job}.md"))
}

/// Blocking; `None` when there is none.
pub(crate) fn load(folder: &Path, job: &str) -> Option<String> {
    let file = std::fs::File::open(file(folder, job)).ok()?;
    let mut text = String::new();
    file.take(MAX_FILE_BYTES).read_to_string(&mut text).ok()?;
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_are_read_whole() {
        let dir = tempfile::tempdir().unwrap();
        assert!(load(dir.path(), "t1").is_none());
        std::fs::write(dir.path().join("t1.md"), "# Report").unwrap();
        assert_eq!(load(dir.path(), "t1").as_deref(), Some("# Report"));
    }
}
