//! Databases that test builds of the crew board left (`docs/data-model.md`〈遷移與備份〉).
//!
//! Those builds ran the board's migrations as 71 (`crew_board`) and 72 (`crew_verify`), before the
//! plugins' 0071 and 0072 took those places and the board's became 0073 and 0074. Such a database
//! has what 0073 (and, at 72, 0074) makes but nothing of 0071 and 0072, so the usual upgrade fails
//! at `table crew_threads already exists`. Instead, the two places after its version run 0071 and
//! 0072, in the one transaction of the whole upgrade; at 71, 0074 then runs as usual.

use rusqlite::{Connection, Transaction};
use rusqlite_migration::{HookResult, M};

use crate::test_builds::{has_column, has_table};

/// The place of `0074_crew_verify.sql` in the list: shorter lists have no board to fill in around.
const THROUGH_THE_BOARD: usize = 74;

/// The tables `0073_crew_board.sql` makes; it also gives each task's paths a `kind`.
const BOARD_TABLES: [&str; 5] = [
    "crew_threads",
    "crew_posts",
    "crew_post_deliveries",
    "crew_board_once",
    "crew_board_hours",
];

/// The columns `0074_crew_verify.sql` adds.
const VERIFIER_COLUMNS: [(&str, &str); 2] =
    [("crew_posts", "from_text"), ("crew_tasks", "verification")];

const CREW_PLUGINS: &str = include_str!("../migrations/0071_crew_plugins.sql");
const PLUGIN_GRANTS: &str = include_str!("../migrations/0072_plugin_grants.sql");

/// The indexes of `0073_crew_board.sql` that the first test build's board lacked, worded as there
/// so that the schema reads as a new database's.
const BOARD_INDEXES: &str = "\
CREATE INDEX IF NOT EXISTS crew_threads_waiting ON crew_threads(goal_id, updated_at)
  WHERE state = 'with_lead' OR is_for_you = 1;
CREATE INDEX IF NOT EXISTS crew_posts_timed ON crew_posts(seq)
  WHERE kind = 'question' AND due_left IS NOT NULL;
";

/// A database a test build of the board left: at 71, or at 72 with the verifiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct BoardTestBuild {
    version: usize,
}

impl BoardTestBuild {
    /// One is at 71 or 72, has nothing of 0071 or 0072, has the tables of 0073 and the `kind` it
    /// gives paths, and has the columns of 0074 exactly when at 72. A database of 0.1.60 at 71
    /// has no board and one of 0.1.61 at 72 has the grants; those, and any other mix, upgrade as
    /// usual, as does a board short of any of these: the repair skips 0073 (and, at 72, 0074).
    pub(crate) fn recognize(conn: &Connection, steps: usize) -> rusqlite::Result<Option<Self>> {
        if steps < THROUGH_THE_BOARD {
            return Ok(None);
        }
        let version: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        let (version, has_verifiers) = match version {
            71 => (71, false),
            72 => (72, true),
            _ => return Ok(None),
        };
        if has_table(conn, "plugin_grants")? || has_column(conn, "crew_task_history", "plugin")? {
            return Ok(None);
        }
        for table in BOARD_TABLES {
            if !has_table(conn, table)? {
                return Ok(None);
            }
        }
        if !has_column(conn, "crew_task_paths", "kind")? {
            return Ok(None);
        }
        for (table, column) in VERIFIER_COLUMNS {
            if has_column(conn, table, column)? != has_verifiers {
                return Ok(None);
            }
        }
        Ok(Some(Self { version }))
    }

    pub(crate) fn version(self) -> usize {
        self.version
    }

    /// Puts 0071, with the indexes the board may lack, and 0072 in the two places after the
    /// build's version.
    pub(crate) fn fill_in(self, steps: &mut [M<'static>]) {
        steps[self.version] = M::up_with_hook(CREW_PLUGINS, add_board_indexes);
        steps[self.version + 1] = M::up(PLUGIN_GRANTS);
    }
}

fn add_board_indexes(tx: &Transaction<'_>) -> HookResult {
    tx.execute_batch(BOARD_INDEXES)?;
    Ok(())
}
