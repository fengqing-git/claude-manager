//! Git on branches nobody has checked out, which the crew merges and lands with
//! (`crate::crew::git`).

pub(crate) mod commands;
#[cfg(test)]
#[cfg(unix)]
pub(crate) mod tests;
