//! Making worktrees in turn: git in Linux creates every file through the shared folder, which
//! takes minutes for a large repository on a busy computer. One worktree is made at a time per
//! repository, and [`MAX_MAKING`] at once in all of them, so that tasks do not slow each other
//! down.

use std::time::Duration;

#[path = "worktree_line.rs"]
mod line;

pub(crate) use self::line::{Turn, Worktrees};

/// How long `git worktree add` (or `remove`) may take.
pub(crate) const WORKTREE_LIMIT: Duration = Duration::from_secs(10 * 60);
/// Worktrees made at once in every repository and account. Each runs
/// `git_worktrees::CHECKOUT_WORKERS` git processes that create files; two of them fill the 16
/// workers of one account's shared-folder device, and more only share the same Mac disk among
/// more tasks, so each would finish later.
pub(in crate::team) const MAX_MAKING: usize = 2;
