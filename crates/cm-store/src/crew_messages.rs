//! Messages to tasks not read yet, 駕駛員's news, and the one-time conversion of the old teams
//! into 協作 (`docs/crew.md`).

use jiff::Timestamp;
use rusqlite::{OptionalExtension, params};

use crate::Store;
use crate::convert::{millis, timestamp};
use crate::crew::{CrewProjectRecord, write_project};
use crate::crew_goals::{CrewGoalRecord, write_goal};
use crate::crew_tasks::{CrewHistoryRecord, CrewTaskRecord, insert_history, insert_task};
use crate::error::StoreError;

pub(crate) const CONVERTED: &str = "converted_at";
const CONVERTED_TEAMS: &str = "converted_teams";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrewMessageRecord {
    pub id: String,
    pub task: String,
    /// `you`, `lead`, `member` or `plugin`; a plugin's text is already marked as its words.
    pub speaker: String,
    pub text: String,
    pub images: Vec<CrewImageRecord>,
    pub at: Timestamp,
}

#[derive(Clone, PartialEq, Eq)]
pub struct CrewImageRecord {
    pub media_type: String,
    /// A `TeamImage` as JSON.
    pub view: String,
    pub data: Vec<u8>,
}

impl std::fmt::Debug for CrewImageRecord {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("CrewImageRecord")
            .field("media_type", &self.media_type)
            .field("bytes", &self.data.len())
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrewNewsRecord {
    /// Set by the store when it is added.
    pub id: i64,
    pub goal: String,
    pub kind: String,
    pub task: Option<String>,
    /// JSON the daemon writes.
    pub body: String,
    pub wakes: bool,
    pub at: Timestamp,
}

/// One task the conversion writes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrewConvertedTask {
    pub task: CrewTaskRecord,
    pub spec: String,
    pub report: Option<String>,
    pub history: Vec<CrewHistoryRecord>,
    pub message: Option<CrewMessageRecord>,
}

/// Everything the conversion writes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CrewConversion {
    pub projects: Vec<CrewProjectRecord>,
    /// Project, text, who wrote it and when.
    pub handbooks: Vec<(String, String, String, Timestamp)>,
    pub goals: Vec<CrewGoalRecord>,
    /// Oldest first.
    pub tasks: Vec<CrewConvertedTask>,
    pub news: Vec<CrewNewsRecord>,
    /// Since when all work is paused.
    pub paused: Option<Timestamp>,
}

impl Store {
    /// Whether the old teams were converted already.
    pub fn is_crew_converted(&self) -> Result<bool, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT value FROM crew_meta WHERE key = ?1",
                [CONVERTED],
                |row| row.get::<_, String>(0),
            )
            .optional()?
            .is_some())
    }

    /// The old teams that were converted, whatever became of their projects.
    pub fn crew_converted_teams(&self) -> Result<Vec<String>, StoreError> {
        let kept: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM crew_meta WHERE key = ?1",
                [CONVERTED_TEAMS],
                |row| row.get(0),
            )
            .optional()?;
        match kept {
            Some(kept) => serde_json::from_str(&kept).map_err(|_| StoreError::Corrupt("crew_meta")),
            None => Ok(Vec::new()),
        }
    }

    /// Writes what the old teams became, all of it or nothing, and only once; whether it did.
    pub fn convert_to_crew(
        &mut self,
        conversion: &CrewConversion,
        at: Timestamp,
    ) -> Result<bool, StoreError> {
        let tx = self.conn.transaction()?;
        let is_first = tx.execute(
            "INSERT INTO crew_meta (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO NOTHING",
            params![CONVERTED, at.to_string()],
        )? > 0;
        if !is_first {
            return Ok(false);
        }
        let teams: Vec<&str> = conversion
            .projects
            .iter()
            .map(|project| project.id.as_str())
            .collect();
        tx.execute(
            "INSERT INTO crew_meta (key, value) VALUES (?1, ?2)",
            params![
                CONVERTED_TEAMS,
                serde_json::to_string(&teams).map_err(StoreError::Encode)?
            ],
        )?;
        for project in &conversion.projects {
            write_project(&tx, project)?;
        }
        for (project, text, by, at) in &conversion.handbooks {
            tx.execute(
                "UPDATE crew_projects SET handbook = ?2, handbook_at = ?3, handbook_by = ?4 \
                 WHERE id = ?1",
                params![project, text, millis(*at), by],
            )?;
        }
        for goal in &conversion.goals {
            write_goal(&tx, goal)?;
        }
        for converted in &conversion.tasks {
            insert_task(
                &tx,
                &converted.task,
                &converted.spec,
                converted.report.as_deref(),
            )?;
            for entry in &converted.history {
                insert_history(&tx, &converted.task.id, entry)?;
            }
            if let Some(message) = &converted.message {
                write_message(&tx, message)?;
            }
        }
        for news in &conversion.news {
            write_news(&tx, news)?;
        }
        if let Some(since) = conversion.paused {
            crate::crew_goals::pause(&tx, since)?;
        }
        tx.commit()?;
        Ok(true)
    }

    /// Every message not read yet, oldest first, without their pictures.
    pub fn crew_messages(&self) -> Result<Vec<CrewMessageRecord>, StoreError> {
        let mut statement = self
            .conn
            .prepare("SELECT id, task_id, speaker, text, at FROM crew_messages ORDER BY at, id")?;
        let messages = statement
            .query_map([], |row| {
                Ok(CrewMessageRecord {
                    id: row.get("id")?,
                    task: row.get("task_id")?,
                    speaker: row.get("speaker")?,
                    text: row.get("text")?,
                    images: Vec::new(),
                    at: timestamp(row, "at")?,
                })
            })?
            .collect::<Result<_, _>>()?;
        Ok(messages)
    }

    pub fn crew_message_images(&self, message: &str) -> Result<Vec<CrewImageRecord>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT media_type, view, data FROM crew_message_images WHERE message_id = ?1 \
             ORDER BY position",
        )?;
        let images = statement
            .query_map([message], |row| {
                Ok(CrewImageRecord {
                    media_type: row.get("media_type")?,
                    view: row.get("view")?,
                    data: row.get("data")?,
                })
            })?
            .collect::<Result<_, _>>()?;
        Ok(images)
    }

    pub fn add_crew_message(&mut self, message: &CrewMessageRecord) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        write_message(&tx, message)?;
        tx.commit()?;
        Ok(())
    }

    /// A message was read, or never will be.
    pub fn remove_crew_message(&mut self, id: &str) -> Result<(), StoreError> {
        self.conn
            .execute("DELETE FROM crew_messages WHERE id = ?1", [id])?;
        Ok(())
    }

    pub fn add_crew_news(&mut self, news: &CrewNewsRecord) -> Result<i64, StoreError> {
        let tx = self.conn.transaction()?;
        let id = write_news(&tx, news)?;
        tx.commit()?;
        Ok(id)
    }

    /// News not handed over yet, oldest first: one goal's, or every goal's.
    pub fn crew_news(&self, goal: Option<&str>) -> Result<Vec<CrewNewsRecord>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT id, goal_id, kind, task_id, body, wakes, at FROM crew_news \
             WHERE ?1 IS NULL OR goal_id = ?1 ORDER BY id",
        )?;
        let news = statement
            .query_map([goal], |row| {
                Ok(CrewNewsRecord {
                    id: row.get("id")?,
                    goal: row.get("goal_id")?,
                    kind: row.get("kind")?,
                    task: row.get("task_id")?,
                    body: row.get("body")?,
                    wakes: row.get("wakes")?,
                    at: timestamp(row, "at")?,
                })
            })?
            .collect::<Result<_, _>>()?;
        Ok(news)
    }

    pub fn remove_crew_news(&mut self, ids: &[i64]) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        for id in ids {
            tx.execute("DELETE FROM crew_news WHERE id = ?1", [id])?;
        }
        tx.commit()?;
        Ok(())
    }
}

fn write_message(
    tx: &rusqlite::Transaction<'_>,
    message: &CrewMessageRecord,
) -> Result<(), StoreError> {
    tx.execute(
        "INSERT INTO crew_messages (id, task_id, speaker, text, at) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            message.id,
            message.task,
            message.speaker,
            message.text,
            millis(message.at)
        ],
    )?;
    for (position, image) in message.images.iter().enumerate() {
        tx.execute(
            "INSERT INTO crew_message_images (message_id, position, media_type, view, data) \
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                message.id,
                i64::try_from(position).unwrap_or(i64::MAX),
                image.media_type,
                image.view,
                image.data
            ],
        )?;
    }
    Ok(())
}

fn write_news(tx: &rusqlite::Transaction<'_>, news: &CrewNewsRecord) -> Result<i64, StoreError> {
    tx.execute(
        "INSERT INTO crew_news (goal_id, kind, task_id, body, wakes, at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            news.goal,
            news.kind,
            news.task,
            news.body,
            news.wakes,
            millis(news.at)
        ],
    )?;
    Ok(tx.last_insert_rowid())
}
