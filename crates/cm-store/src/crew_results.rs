//! What finished tasks came to (`docs/crew.md`〈結果〉): whose work is in the work branch, whose
//! waits to be, and which were closed without being merged. A closed task's `closed` JSON says
//! how it was closed and, once its work is in the work branch, since when (`landedAt`).

use jiff::Timestamp;
use rusqlite::params;

use crate::Store;
use crate::convert::millis;
use crate::error::StoreError;

/// How a closed task was closed, NULL when that is not known.
const HOW: &str = "(CASE WHEN json_valid(closed) THEN json_extract(closed, '$.how') END)";
/// Since when a closed task's work is in the work branch.
const LANDED_AT: &str =
    "(CASE WHEN json_valid(closed) THEN json_extract(closed, '$.landedAt') END)";
const HAND_IN_STATE: &str =
    "(CASE WHEN json_valid(hand_in) THEN json_extract(hand_in, '$.state') END)";
/// When the hand-in was made, in milliseconds.
const HAND_IN_AT: &str = "(CASE WHEN json_valid(hand_in) THEN \
     CAST(ROUND((julianday(json_extract(hand_in, '$.at')) - 2440587.5) * 86400000.0) AS INTEGER) \
     END)";

/// What a finished task's work came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrewResult {
    /// Merged, and in the work branch.
    Landed,
    /// Done or handed in and not taken in yet, or merged into the goal's branch only.
    Unlanded,
    /// Closed without being merged.
    Unmerged,
}

impl CrewResult {
    /// The tasks of the result, as SQL over `crew_tasks`.
    pub(crate) fn condition(self) -> String {
        match self {
            Self::Landed => {
                format!("(state = 'closed' AND {HOW} = 'merged' AND {LANDED_AT} IS NOT NULL)")
            }
            // A hand-in the queue merged and that is not taken in yet is pending until the task
            // goes on again (`handin::is_pending`).
            Self::Unlanded => format!(
                "((state = 'closed' AND {HOW} = 'merged' AND {LANDED_AT} IS NULL) \
                 OR state = 'done' OR (state <> 'closed' AND ({HAND_IN_STATE} \
                 IN ('sending', 'queued', 'verifying') OR ({HAND_IN_STATE} = 'merged' \
                 AND settled_at <= {HAND_IN_AT}))))"
            ),
            Self::Unmerged => format!("(state = 'closed' AND {HOW} IS NOT 'merged')"),
        }
    }
}

/// How a goal's closed tasks ended.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CrewClosedTally {
    pub closed: u32,
    /// Merged, and in the work branch.
    pub landed: u32,
    /// Merged into the goal's branch only.
    pub merged: u32,
}

/// What `crew.flow` reads of a goal's closed tasks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CrewFlowRecord {
    /// Whose work reached the work branch from the start of today on, and the day before.
    pub landed_today: u32,
    pub landed_yesterday: u32,
    /// Merged into the goal's branch only: how many, the sums of when each was done and when
    /// each was closed (in milliseconds), and when the first of them was closed.
    pub merged: u32,
    pub merged_done_sum: i64,
    pub merged_closed_sum: i64,
    pub merged_since: Option<Timestamp>,
}

impl Store {
    /// Each goal's closed tasks by how they ended, or only `goal`'s; tasks in `open_again`
    /// (ids) are open again, whatever the store still says.
    pub fn crew_closed_tally(
        &self,
        goal: Option<&str>,
        open_again: &[String],
    ) -> Result<Vec<(String, CrewClosedTally)>, StoreError> {
        let of_goal = if goal.is_some() {
            "AND goal_id = ?2"
        } else {
            "AND ?2 IS NULL"
        };
        let mut statement = self.conn.prepare(&format!(
            "SELECT goal_id, COUNT(*), \
             COUNT(CASE WHEN {HOW} = 'merged' AND {LANDED_AT} IS NOT NULL THEN 1 END), \
             COUNT(CASE WHEN {HOW} = 'merged' AND {LANDED_AT} IS NULL THEN 1 END) \
             FROM crew_tasks WHERE state = 'closed' {of_goal} \
             AND id NOT IN (SELECT value FROM json_each(?1)) GROUP BY goal_id"
        ))?;
        let left_out = serde_json::to_string(open_again).unwrap_or_else(|_| "[]".into());
        let tally = statement
            .query_map(params![left_out, goal], |row| {
                Ok((
                    row.get(0)?,
                    CrewClosedTally {
                        closed: row.get(1)?,
                        landed: row.get(2)?,
                        merged: row.get(3)?,
                    },
                ))
            })?
            .collect::<Result<_, _>>()?;
        Ok(tally)
    }

    /// The goal's tasks closed merged up to `until` have their work in the work branch since
    /// `at`: it landed, or its branch has nothing the work branch has not. How many were not
    /// marked so yet.
    pub fn mark_crew_landed(
        &mut self,
        goal: &str,
        until: Timestamp,
        at: Timestamp,
    ) -> Result<usize, StoreError> {
        let marked = self.conn.execute(
            &format!(
                "UPDATE crew_tasks SET closed = json_set(closed, '$.landedAt', ?3) \
                 WHERE goal_id = ?1 AND state = 'closed' AND since <= ?2 \
                 AND {HOW} = 'merged' AND {LANDED_AT} IS NULL"
            ),
            params![goal, millis(until), at.to_string()],
        )?;
        Ok(marked)
    }

    /// What a project's merge queue took in is in the work branch since it was closed: marks
    /// those closed before that was kept. How many.
    pub fn mark_crew_taken_in(&mut self) -> Result<usize, StoreError> {
        let marked = self.conn.execute(
            &format!(
                "UPDATE crew_tasks \
                 SET closed = json_set(closed, '$.landedAt', json_extract(closed, '$.at')) \
                 WHERE state = 'closed' AND {HOW} = 'merged' AND {LANDED_AT} IS NULL \
                 AND {HAND_IN_STATE} = 'merged'"
            ),
            [],
        )?;
        Ok(marked)
    }

    /// The goal's landed tasks of today (from `today` on) and the day before (from
    /// `yesterday`), and those merged into its branch only.
    pub fn crew_flow(
        &self,
        goal: &str,
        yesterday: Timestamp,
        today: Timestamp,
    ) -> Result<CrewFlowRecord, StoreError> {
        let (landed_today, landed_yesterday) = self.conn.query_row(
            &format!(
                "SELECT COUNT(CASE WHEN landed >= ?3 THEN 1 END), \
                 COUNT(CASE WHEN landed >= ?2 AND landed < ?3 THEN 1 END) \
                 FROM (SELECT CAST(strftime('%s', {LANDED_AT}) AS INTEGER) AS landed \
                 FROM crew_tasks WHERE goal_id = ?1 AND state = 'closed' AND {HOW} = 'merged')"
            ),
            params![goal, yesterday.as_second(), today.as_second()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        let (merged, done, closed, first): (u32, Option<i64>, Option<i64>, Option<i64>) =
            self.conn.query_row(
                &format!(
                    "SELECT COUNT(*), SUM(COALESCE(settled_at, since)), SUM(since), MIN(since) \
                     FROM crew_tasks WHERE goal_id = ?1 AND state = 'closed' \
                     AND {HOW} = 'merged' AND {LANDED_AT} IS NULL"
                ),
                [goal],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )?;
        Ok(CrewFlowRecord {
            landed_today,
            landed_yesterday,
            merged,
            merged_done_sum: done.unwrap_or(0),
            merged_closed_sum: closed.unwrap_or(0),
            merged_since: first.and_then(|first| Timestamp::from_millisecond(first).ok()),
        })
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;
    use crate::crew_tasks::tests::{at, task, with_goal};
    use crate::crew_tasks::{CrewTaskFilter, CrewTaskRecord};

    fn closed(id: &str, closed: Option<&str>, since: i64) -> CrewTaskRecord {
        let mut task = task(id, "oaaaaa", "closed");
        task.closed = closed.map(str::to_owned);
        task.since = at(since);
        task.settled_at = Some(at(since - 5));
        task
    }

    fn with_results() -> (tempfile::TempDir, Store) {
        let (dir, mut store, _) = with_goal();
        let landed = r#"{"how":"merged","by":"lead","at":"1970-01-01T00:00:40Z","landedAt":"1970-01-01T00:00:40Z"}"#;
        let merged = r#"{"how":"merged","by":"lead","at":"1970-01-01T00:00:10Z"}"#;
        let mut taken_in = closed("tbbbbb", Some(merged), 12);
        taken_in.hand_in = Some(r#"{"state":"merged","at":"1970-01-01T00:00:08Z"}"#.into());
        let mut queued = task("tggggg", "oaaaaa", "stopped");
        queued.hand_in = Some(r#"{"state":"queued","at":"1970-01-01T00:00:08Z"}"#.into());
        let merged_hand_in = r#"{"state":"merged","at":"1970-01-01T00:00:08.500Z"}"#;
        let mut not_taken_in = task("tjjjjj", "oaaaaa", "stopped");
        not_taken_in.hand_in = Some(merged_hand_in.into());
        not_taken_in.settled_at = Some(at(8));
        let mut went_on = task("tkkkkk", "oaaaaa", "working");
        went_on.hand_in = Some(merged_hand_in.into());
        went_on.settled_at = Some(at(9));
        let tasks = [
            closed("taaaaa", Some(landed), 40),
            taken_in,
            closed("tccccc", Some(merged), 10),
            closed("tddddd", Some(merged), 50),
            closed("teeeee", Some(r#"{"how":"accepted"}"#), 20),
            closed("tfffff", None, 20),
            queued,
            not_taken_in,
            went_on,
            task("thhhhh", "oaaaaa", "done"),
            task("tiiiii", "oaaaaa", "working"),
        ];
        let tasks: Vec<_> = tasks
            .into_iter()
            .map(|task| (task, String::new()))
            .collect();
        store.add_crew_tasks(&tasks).unwrap();
        (dir, store)
    }

    fn of_result(store: &Store, result: CrewResult) -> Vec<String> {
        let filter = CrewTaskFilter {
            goal: Some("oaaaaa".into()),
            result: Some(result),
            limit: 100,
            ..CrewTaskFilter::default()
        };
        let mut ids: Vec<String> = store
            .crew_task_page(&filter)
            .unwrap()
            .0
            .into_iter()
            .map(|task| task.id)
            .collect();
        ids.sort();
        ids
    }

    #[test]
    fn closed_tasks_are_told_apart_by_whether_their_work_is_in_the_work_branch() {
        let (_dir, mut store) = with_results();
        let tally = |store: &Store, open_again: &[String]| {
            store.crew_closed_tally(Some("oaaaaa"), open_again).unwrap()
        };
        let counts = |closed, landed, merged| {
            vec![(
                "oaaaaa".to_owned(),
                CrewClosedTally {
                    closed,
                    landed,
                    merged,
                },
            )]
        };
        assert_eq!(tally(&store, &[]), counts(6, 1, 3));
        assert_eq!(store.crew_closed_tally(None, &[]).unwrap(), counts(6, 1, 3));
        assert_eq!(
            tally(&store, &["tddddd".into()]),
            counts(5, 1, 2),
            "a task open again is not closed"
        );

        assert_eq!(store.mark_crew_taken_in().unwrap(), 1);
        assert_eq!(store.mark_crew_taken_in().unwrap(), 0);
        assert_eq!(tally(&store, &[]), counts(6, 2, 2));
        assert_eq!(store.mark_crew_landed("oaaaaa", at(30), at(35)).unwrap(), 1);
        assert_eq!(
            tally(&store, &[]),
            counts(6, 3, 1),
            "what closed later waits"
        );
        let marked = store.crew_task("tccccc").unwrap().unwrap().closed.unwrap();
        assert!(
            marked.contains(r#""landedAt":"1970-01-01T00:00:35Z""#),
            "{marked}"
        );
        let taken_in = store.crew_task("tbbbbb").unwrap().unwrap().closed.unwrap();
        assert!(
            taken_in.contains(r#""landedAt":"1970-01-01T00:00:10Z""#),
            "{taken_in}"
        );

        assert_eq!(
            of_result(&store, CrewResult::Landed),
            ["taaaaa", "tbbbbb", "tccccc"]
        );
        assert_eq!(
            of_result(&store, CrewResult::Unlanded),
            ["tddddd", "tggggg", "thhhhh", "tjjjjj"]
        );
        assert_eq!(
            of_result(&store, CrewResult::Unmerged),
            ["teeeee", "tfffff"]
        );
    }

    #[test]
    fn the_flow_counts_what_landed_each_day_and_what_waits_to() {
        let (_dir, mut store) = with_results();
        store.mark_crew_landed("oaaaaa", at(30), at(35)).unwrap();
        let flow = store.crew_flow("oaaaaa", at(20), at(38)).unwrap();
        assert_eq!(
            flow,
            CrewFlowRecord {
                landed_today: 1,
                landed_yesterday: 2,
                merged: 1,
                merged_done_sum: 45_000,
                merged_closed_sum: 50_000,
                merged_since: Some(at(50)),
            }
        );
        assert_eq!(
            store
                .crew_flow("oaaaaa", at(0), at(1))
                .unwrap()
                .landed_yesterday,
            0
        );
    }
}
