//! Databases that test builds left, which the usual upgrade cannot take (`docs/data-model.md`
//! 〈遷移與備份〉): `migrate` recognizes one before it upgrades and fills in what the build left
//! out, in the one transaction of the whole upgrade.

use rusqlite::Connection;
use rusqlite_migration::M;

use crate::approval_rules_test_build::ApprovalRulesTestBuild;
use crate::crew_board_test_builds::BoardTestBuild;

/// A database a test build left. The board's have the board's tables and the approval rules'
/// has none of them, so at most one kind fits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TestBuild {
    Board(BoardTestBuild),
    ApprovalRules(ApprovalRulesTestBuild),
}

impl TestBuild {
    pub(crate) fn recognize(conn: &Connection, steps: usize) -> rusqlite::Result<Option<Self>> {
        if let Some(build) = BoardTestBuild::recognize(conn, steps)? {
            return Ok(Some(Self::Board(build)));
        }
        Ok(ApprovalRulesTestBuild::recognize(conn, steps)?.map(Self::ApprovalRules))
    }

    pub(crate) fn fill_in(self, steps: &mut [M<'static>]) {
        match self {
            Self::Board(build) => build.fill_in(steps),
            Self::ApprovalRules(build) => build.fill_in(steps),
        }
    }

    /// What the build was a test of.
    pub(crate) fn of(self) -> &'static str {
        match self {
            Self::Board(_) => "the crew board",
            Self::ApprovalRules(_) => "the crew's approval rules",
        }
    }

    /// The version the build left the database at.
    pub(crate) fn version(self) -> usize {
        match self {
            Self::Board(build) => build.version(),
            Self::ApprovalRules(build) => build.version(),
        }
    }
}

pub(crate) fn has_table(conn: &Connection, name: &str) -> rusqlite::Result<bool> {
    conn.query_row(
        "SELECT count(*) > 0 FROM sqlite_master WHERE type = 'table' AND name = ?1",
        [name],
        |row| row.get(0),
    )
}

pub(crate) fn has_column(conn: &Connection, table: &str, column: &str) -> rusqlite::Result<bool> {
    conn.query_row(
        "SELECT count(*) > 0 FROM pragma_table_info(?1) WHERE name = ?2",
        [table, column],
        |row| row.get(0),
    )
}
