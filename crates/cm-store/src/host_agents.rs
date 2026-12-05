//! Agents on this computer that main accounts may hand tasks to.

use cm_model::InstanceId;
use jiff::Timestamp;
use rusqlite::{OptionalExtension, Row, params};

use crate::Store;
use crate::convert::{millis, parsed, timestamp};
use crate::error::StoreError;

/// One registered agent. `kind` is `codex`, `claude_code`, `gemini`, `antigravity`, `custom`
/// or `cli`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostAgentRecord {
    pub id: String,
    pub name: String,
    pub kind: String,
    /// The catalog id of a `cli` agent, such as `opencode`; `None` for every other kind.
    pub cli: Option<String>,
    pub program: String,
    pub args: Vec<String>,
    pub model: Option<String>,
    /// Reasoning effort for the agent's own setting; `None` uses its default.
    pub effort: Option<String>,
    pub concurrency: u32,
    pub version: Option<String>,
    pub created_at: Timestamp,
    /// A Codex agent's own `CODEX_HOME`.
    pub codex_home: Option<String>,
}

const COLUMNS: &str = "id, name, kind, cli, program, args, model, effort, concurrency, version, \
    created_at, codex_home";

impl Store {
    /// Every agent, in the order they were added.
    pub fn list_host_agents(&self) -> Result<Vec<HostAgentRecord>, StoreError> {
        let mut statement = self.conn.prepare(&format!(
            "SELECT {COLUMNS} FROM host_agents ORDER BY created_at, id"
        ))?;
        let agents = statement
            .query_map([], agent_from_row)?
            .collect::<Result<_, _>>()?;
        Ok(agents)
    }

    pub fn host_agent(&self, id: &str) -> Result<Option<HostAgentRecord>, StoreError> {
        Ok(self
            .conn
            .query_row(
                &format!("SELECT {COLUMNS} FROM host_agents WHERE id = ?1"),
                [id],
                agent_from_row,
            )
            .optional()?)
    }

    /// Ids an agent has had, tasks included: a new agent never takes one of them.
    pub fn host_agent_ids_in_use(&self) -> Result<Vec<String>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT id FROM host_agents UNION \
             SELECT agent_id FROM team_jobs WHERE agent_id IS NOT NULL",
        )?;
        let ids = statement
            .query_map([], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        Ok(ids)
    }

    /// Fails with `NameTaken` when another agent has the name, ignoring ASCII case.
    pub fn add_host_agent(&mut self, record: &HostAgentRecord) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        require_free_name(&tx, &record.name, &record.id)?;
        tx.execute(
            &format!(
                "INSERT INTO host_agents ({COLUMNS}) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)"
            ),
            params![
                record.id,
                record.name,
                record.kind,
                record.cli,
                record.program,
                encode_args(&record.args)?,
                record.model,
                record.effort,
                record.concurrency,
                record.version,
                millis(record.created_at),
                record.codex_home,
            ],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Replaces everything but the id, kind, catalog CLI and creation time.
    pub fn update_host_agent(&mut self, record: &HostAgentRecord) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        require_free_name(&tx, &record.name, &record.id)?;
        let changed = tx.execute(
            "UPDATE host_agents SET name = ?2, program = ?3, args = ?4, model = ?5, \
             effort = ?6, concurrency = ?7, version = ?8, codex_home = ?9 WHERE id = ?1",
            params![
                record.id,
                record.name,
                record.program,
                encode_args(&record.args)?,
                record.model,
                record.effort,
                record.concurrency,
                record.version,
                record.codex_home,
            ],
        )?;
        if changed == 0 {
            return Err(not_found(&record.id));
        }
        tx.commit()?;
        Ok(())
    }

    pub fn set_host_agent_version(
        &mut self,
        id: &str,
        version: Option<&str>,
    ) -> Result<(), StoreError> {
        self.conn.execute(
            "UPDATE host_agents SET version = ?2 WHERE id = ?1",
            params![id, version],
        )?;
        Ok(())
    }

    /// Removes the agent and every main account's permission to use it; returns those
    /// accounts. Its tasks stay.
    pub fn remove_host_agent(&mut self, id: &str) -> Result<Vec<InstanceId>, StoreError> {
        let tx = self.conn.transaction()?;
        let leaders: Vec<InstanceId> = {
            let mut statement = tx.prepare(
                "SELECT instance_id FROM team_agents WHERE agent_id = ?1 ORDER BY instance_id",
            )?;
            statement
                .query_map([id], |row| {
                    parsed(row, "instance_id", str::parse::<InstanceId>)
                })?
                .collect::<Result<_, _>>()?
        };
        if tx.execute("DELETE FROM host_agents WHERE id = ?1", [id])? == 0 {
            return Err(not_found(id));
        }
        tx.commit()?;
        Ok(leaders)
    }
}

fn require_free_name(
    tx: &rusqlite::Transaction<'_>,
    name: &str,
    id: &str,
) -> Result<(), StoreError> {
    let is_taken: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM host_agents WHERE name = ?1 COLLATE NOCASE AND id <> ?2)",
        params![name, id],
        |row| row.get(0),
    )?;
    if is_taken {
        Err(StoreError::NameTaken(name.to_owned()))
    } else {
        Ok(())
    }
}

fn not_found(id: &str) -> StoreError {
    StoreError::NotFound {
        what: "agent",
        id: id.to_owned(),
    }
}

fn encode_args(args: &[String]) -> Result<String, StoreError> {
    serde_json::to_string(args).map_err(StoreError::Encode)
}

fn agent_from_row(row: &Row<'_>) -> rusqlite::Result<HostAgentRecord> {
    Ok(HostAgentRecord {
        id: row.get("id")?,
        name: row.get("name")?,
        kind: row.get("kind")?,
        cli: row.get("cli")?,
        program: row.get("program")?,
        args: parsed(row, "args", |text| {
            serde_json::from_str::<Vec<String>>(text)
        })?,
        model: row.get("model")?,
        effort: row.get("effort")?,
        concurrency: row.get("concurrency")?,
        version: row.get("version")?,
        created_at: timestamp(row, "created_at")?,
        codex_home: row.get("codex_home")?,
    })
}

#[cfg(test)]
#[path = "host_agents_tests.rs"]
mod tests;
