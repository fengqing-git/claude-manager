//! Syntax of `cm guard`: what the git guard took out of shared repositories.

use clap::Subcommand;

#[derive(Debug, Subcommand)]
pub(crate) enum GuardCommand {
    /// List what was taken out of shared repositories, newest first.
    List {
        /// Print JSON instead of a list.
        #[arg(long)]
        json: bool,
    },
    /// Put an item back, unless its file changed since.
    Restore {
        /// The item's number, as cm guard list shows it.
        id: String,
    },
}
