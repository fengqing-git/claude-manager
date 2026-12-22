//! Removing all of the user's settings at once.

use cm_model::{FolderId, InstanceId, ProxyId, SshServerId};

use crate::Store;
use crate::convert::parsed;
use crate::disk_locations::{self, DiskLocationRecord};
use crate::error::StoreError;

/// What a reset deleted.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Erased {
    pub instances: Vec<InstanceId>,
    pub proxies: Vec<ProxyId>,
    pub folders: Vec<FolderId>,
    /// Keychain names of the MCP servers added in Claude Manager.
    pub mcp_servers: Vec<String>,
    /// SSH servers, whose keychain items (`ssh:<id>`) the caller deletes.
    pub ssh_servers: Vec<SshServerId>,
    /// The folders that held the erased accounts' Linux disks; what is in them stays.
    pub disk_locations: Vec<DiskLocationRecord>,
}

impl Store {
    /// Deletes `instances`, every shared folder, every proxy no remaining account needs, every
    /// disk location none uses, every MCP server added in Claude Manager, every SSH server, every
    /// account's MCP choices, SSH access, collaboration setting and tasks, every team, every agent
    /// on this computer, and every preference except those named in `keep_preferences`, in one
    /// transaction. Any account that remains loses its LAN access. The next slot stays, so slots
    /// are never handed out twice.
    pub fn erase(
        &mut self,
        instances: &[InstanceId],
        keep_preferences: &[&str],
    ) -> Result<Erased, StoreError> {
        let tx = self.conn.transaction()?;
        let mut erased = Erased::default();
        for id in instances {
            if tx.execute("DELETE FROM instances WHERE id = ?1", [id.to_string()])? > 0 {
                erased.instances.push(*id);
            }
        }
        erased.disk_locations = disk_locations::erase_unused(&tx)?;
        erased.folders = ids(&tx, "SELECT id FROM folders ORDER BY path")?;
        tx.execute("DELETE FROM folders", [])?;
        // Before the proxies, which SSH servers may still reference.
        erased.ssh_servers = crate::ssh_servers::erase_all(&tx)?;
        erased.proxies = ids(
            &tx,
            "WITH RECURSIVE needed(id) AS (\
               SELECT proxy_id FROM instances WHERE proxy_id IS NOT NULL \
               UNION \
               SELECT front_id FROM proxies JOIN needed USING (id) WHERE front_id IS NOT NULL) \
             SELECT id FROM proxies WHERE id NOT IN (SELECT id FROM needed) ORDER BY name",
        )?;
        // First on their own, so that none still references another.
        for id in &erased.proxies {
            tx.execute(
                "UPDATE proxies SET front_id = NULL WHERE id = ?1",
                [id.to_string()],
            )?;
        }
        for id in &erased.proxies {
            tx.execute("DELETE FROM proxies WHERE id = ?1", [id.to_string()])?;
        }
        let mut servers = tx.prepare("SELECT id FROM mcp_servers ORDER BY name")?;
        erased.mcp_servers = servers
            .query_map([], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        drop(servers);
        tx.execute("DELETE FROM mcp_servers", [])?;
        tx.execute("DELETE FROM mcp_disabled", [])?;
        tx.execute("DELETE FROM mcp_enabled", [])?;
        tx.execute("DELETE FROM vm_mcp_catalog", [])?;
        tx.execute("DELETE FROM ssh_access", [])?;
        tx.execute("UPDATE instances SET lan_access = 0", [])?;
        tx.execute("DELETE FROM team_jobs", [])?;
        tx.execute("DELETE FROM team_job_history", [])?;
        tx.execute("DELETE FROM team_handoffs", [])?;
        tx.execute("DELETE FROM team_job_dispatch", [])?;
        tx.execute("DELETE FROM team_job_risks", [])?;
        tx.execute("DELETE FROM team_job_links", [])?;
        tx.execute("DELETE FROM team_merge_queue", [])?;
        tx.execute("DELETE FROM team_integrations", [])?;
        tx.execute("DELETE FROM team_check_defs", [])?;
        tx.execute("DELETE FROM team_matrix_results", [])?;
        tx.execute("DELETE FROM team_goal_matrix", [])?;
        tx.execute("DELETE FROM team_outcomes", [])?;
        tx.execute("DELETE FROM team_pause_held", [])?;
        tx.execute("DELETE FROM team_pause", [])?;
        tx.execute("DELETE FROM teams", [])?;
        tx.execute("DELETE FROM crew_projects", [])?;
        tx.execute("DELETE FROM crew_pause", [])?;
        // Only that the old teams were converted stays: there are none left to convert.
        tx.execute(
            "DELETE FROM crew_meta WHERE key <> ?1",
            [crate::crew_messages::CONVERTED],
        )?;
        tx.execute("DELETE FROM crew_worker_states", [])?;
        tx.execute("DELETE FROM team_worker_holds", [])?;
        tx.execute("DELETE FROM team_worker_profiles", [])?;
        tx.execute("DELETE FROM team_settings", [])?;
        tx.execute("DELETE FROM host_agents", [])?;
        let mut preferences = tx.prepare("SELECT key FROM preferences")?;
        let keys: Vec<String> = preferences
            .query_map([], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        drop(preferences);
        for key in keys
            .iter()
            .filter(|key| !keep_preferences.contains(&key.as_str()))
        {
            tx.execute("DELETE FROM preferences WHERE key = ?1", [key])?;
        }
        tx.commit()?;
        Ok(erased)
    }
}

fn ids<T>(conn: &rusqlite::Connection, sql: &str) -> Result<Vec<T>, StoreError>
where
    T: std::str::FromStr,
    T::Err: std::error::Error + Send + Sync + 'static,
{
    let mut statement = conn.prepare(sql)?;
    let ids = statement
        .query_map([], |row| parsed(row, "id", str::parse::<T>))?
        .collect::<Result<_, _>>()?;
    Ok(ids)
}
