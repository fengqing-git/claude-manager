//! The app as a linked window (`docs/desktop.md`〈外接視窗〉): this same program once more,
//! started with [`args::FLAG`], as a window onto a daemon that one of this computer's plugins
//! leads to. Claude Manager starts it ([`parent`]) when the daemon lists one; the program takes
//! the window over from this computer's daemon and from then on talks to the other one alone
//! ([`child`]).
//!
//! That other daemon may be anyone's program. Nothing it says does anything on this computer
//! unless the person asked for it in the window: only the commands in [`commands::ALLOWED`]
//! are there at all, and those that reach out of the window are checked once more (`trust`).

mod args;
mod child;
pub(crate) mod commands;
pub(crate) mod parent;
mod text;
pub(crate) mod trust;

pub(crate) use self::args::{Asked, asked, is_window_id};
pub(crate) use self::child::run;
