//! The computer's rules for its list, written once: the computer applies them to build what a
//! phone reads, and a phone may fall back on them to group `chat.list` of an older computer. They
//! follow the computer's sidebar (`apps/desktop/src/features/sidebar/`); the cases of
//! `cm-daemon`'s `remote/list/sidebar_cases.json` hold both to the same answers.

mod paths;
mod tasks;
mod title;
mod tree;

pub use paths::{ProjectName, base_name, is_within, plain_path, project_key, project_names};
pub use tasks::{PlacedTask, TaskRef, place_tasks};
pub use title::{RowTitle, TitlePlace, TitleSources, TitleWords, choose_title, row_title};
pub use tree::{Tree, TreeChat, TreeGroup, TreeProject, build_tree};
