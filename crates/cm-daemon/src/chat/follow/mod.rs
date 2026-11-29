//! How a runner follows its host's roles like a viewer would, without ever holding them up
//! (stage2.md, 誰餵它): the bridge's lines by number, from memory or else from the line log on
//! disk, and the terminal's output by position into the runner's own screen, rebuilt from the
//! terminal log's snapshot when it fell further behind than the log keeps.

mod bytes;
mod hold;
mod lines;
mod watcher;

pub(crate) use bytes::ByteFollower;
pub(crate) use hold::holds_resizes;
pub(crate) use lines::LineFollower;
pub(crate) use watcher::{Interest, ScreenFact};

#[cfg(test)]
mod tests;
