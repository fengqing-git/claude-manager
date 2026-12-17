//! The database a test build of the approval rules left (`docs/data-model.md`〈遷移與備份〉).
//!
//! That build ran the rules as its 71st migration, after 0.1.59's 70, before the plugins' 0071 and
//! 0072 and the board's 0073 and 0074 took places 71 to 74 and the rules became 0075, which reads
//! as the build's file does. Its database is at 71 with what 0075 makes and nothing of 0071 to
//! 0074, so the usual upgrade, which would never run 0071, fails at `table crew_task_allowed
//! already exists`. Instead, the four places after 71 run 0071 to 0074 and 0075 is skipped, in the
//! one transaction of the whole upgrade.

use rusqlite::Connection;
use rusqlite_migration::M;

use crate::test_builds::{has_column, has_table};

/// The version the build left: 0.1.59's migrations and the rules.
const LEFT_AT: usize = 71;

/// The place of `0075_crew_approval_rules.sql` in the list: shorter lists have no rules to skip.
const THROUGH_THE_RULES: usize = 75;

const RULES: &str = include_str!("../migrations/0075_crew_approval_rules.sql");

/// What took places 71 to 74 meanwhile, in their order.
const LEFT_OUT: [&str; 4] = [
    include_str!("../migrations/0071_crew_plugins.sql"),
    include_str!("../migrations/0072_plugin_grants.sql"),
    include_str!("../migrations/0073_crew_board.sql"),
    include_str!("../migrations/0074_crew_verify.sql"),
];

/// The tables 0072 and 0073 make.
const LATER_TABLES: [&str; 7] = [
    "plugin_grants",
    "plugin_grant_refusals",
    "crew_threads",
    "crew_posts",
    "crew_post_deliveries",
    "crew_board_once",
    "crew_board_hours",
];

/// The columns 0071, 0073 and 0074 give tables of 0.1.59.
const LATER_COLUMNS: [(&str, &str); 6] = [
    ("crew_task_history", "plugin"),
    ("crew_asks", "plugin"),
    ("crew_pause", "plugin"),
    ("crew_members", "held_by"),
    ("crew_task_paths", "kind"),
    ("crew_tasks", "verification"),
];

/// What `sqlite_master` holds on some tables: each table, index and trigger by type, name and SQL.
type Objects = Vec<(String, String, Option<String>)>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ApprovalRulesTestBuild;

impl ApprovalRulesTestBuild {
    /// One is at 71, has none of the tables and columns 0071 to 0074 make, and has the tables and
    /// the index of 0075 as 0075 makes them, with nothing else on those tables. A database of
    /// 0.1.60 at 71 has 0071's columns and none of the rules; it, and any other mix, upgrades as
    /// usual, as does a database short of anything of 0075 or with more: the repair skips 0075.
    pub(crate) fn recognize(conn: &Connection, steps: usize) -> rusqlite::Result<Option<Self>> {
        if steps < THROUGH_THE_RULES {
            return Ok(None);
        }
        let version: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        if usize::try_from(version) != Ok(LEFT_AT) {
            return Ok(None);
        }
        for table in LATER_TABLES {
            if has_table(conn, table)? {
                return Ok(None);
            }
        }
        for (table, column) in LATER_COLUMNS {
            if has_column(conn, table, column)? {
                return Ok(None);
            }
        }
        let (tables, made) = made_by_the_rules()?;
        if objects_on(conn, &tables)? != made {
            return Ok(None);
        }
        Ok(Some(Self))
    }

    pub(crate) fn version(self) -> usize {
        LEFT_AT
    }

    /// Puts 0071 to 0074 in the four places after the build's version, 0075's the last of them.
    pub(crate) fn fill_in(self, steps: &mut [M<'static>]) {
        for (step, sql) in steps[LEFT_AT..].iter_mut().zip(LEFT_OUT) {
            *step = M::up(sql);
        }
    }
}

/// The tables 0075 makes and what `sqlite_master` holds on them, as it makes them on its own.
fn made_by_the_rules() -> rusqlite::Result<(Vec<String>, Objects)> {
    let probe = Connection::open_in_memory()?;
    probe.execute_batch(RULES)?;
    let tables: Vec<String> = probe
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")?
        .query_map([], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    let made = objects_on(&probe, &tables)?;
    Ok((tables, made))
}

fn objects_on(conn: &Connection, tables: &[String]) -> rusqlite::Result<Objects> {
    let mut statement = conn.prepare(
        "SELECT type, name, sql FROM sqlite_master WHERE tbl_name = ?1 ORDER BY type, name",
    )?;
    let mut objects = Vec::new();
    for table in tables {
        let rows =
            statement.query_map([table], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
        for object in rows {
            objects.push(object?);
        }
    }
    Ok(objects)
}
