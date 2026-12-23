//! What git last found in the spare worktrees: while one holds the same (`held.rs`), git does not
//! look through it again (`spare.rs`).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

/// What git last found in each spare, by folder: whether it was clean, and what it held then.
#[derive(Default)]
pub(super) struct Seen {
    found: Mutex<HashMap<PathBuf, (u64, bool)>>,
}

impl Seen {
    /// Whether `spare` was clean when git last looked, if it holds what it held then.
    pub(super) fn was_clean(&self, spare: &Path, holds: Option<u64>) -> Option<bool> {
        let holds = holds?;
        let &(held, is_clean) = self.locked().get(spare)?;
        (held == holds).then_some(is_clean)
    }

    /// What git found in `spare`, which held `holds` just before; nothing is kept without it.
    pub(super) fn found(&self, spare: &Path, holds: Option<u64>, is_clean: bool) {
        let mut found = self.locked();
        match holds {
            Some(holds) => found.insert(spare.to_owned(), (holds, is_clean)),
            None => found.remove(spare),
        };
    }

    /// Forgets those in `worktrees` that are not among `spares` any more.
    pub(super) fn keep_only(&self, worktrees: &Path, spares: &[PathBuf]) {
        self.locked()
            .retain(|spare, _| !spare.starts_with(worktrees) || spares.contains(spare));
    }

    fn locked(&self) -> std::sync::MutexGuard<'_, HashMap<PathBuf, (u64, bool)>> {
        self.found.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_git_found_holds_only_while_the_spare_holds_the_same() {
        let seen = Seen::default();
        let spare = Path::new("/r/.claude/worktrees/cm-spare-0123456789ab-a1b2");
        assert_eq!(seen.was_clean(spare, Some(1)), None, "git never looked");
        seen.found(spare, Some(1), true);
        assert_eq!(seen.was_clean(spare, Some(1)), Some(true));
        assert_eq!(seen.was_clean(spare, Some(2)), None);
        assert_eq!(seen.was_clean(spare, None), None);
        seen.found(spare, Some(2), false);
        assert_eq!(seen.was_clean(spare, Some(2)), Some(false));
        seen.found(spare, None, true);
        assert_eq!(
            seen.was_clean(spare, Some(2)),
            None,
            "not kept without what it held"
        );
        seen.found(spare, Some(3), true);
        seen.keep_only(Path::new("/r/.claude/worktrees"), &[]);
        assert_eq!(seen.was_clean(spare, Some(3)), None, "taken or removed");
    }
}
