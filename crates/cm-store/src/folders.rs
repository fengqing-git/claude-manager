use std::collections::BTreeMap;

use cm_model::{Folder, FolderId, FolderIdentity, InstanceId};
use jiff::Timestamp;
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::Store;
use crate::convert::{millis, parsed, timestamp};
use crate::error::StoreError;

const COLUMNS: &str = "id, path, file_id, birth_ns, created_at";

/// A shared folder and the accounts that may see it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderRecord {
    pub folder: Folder,
    pub instances: Vec<InstanceId>,
    /// The accounts of `instances` that only read the folder; the others may change it too.
    pub read_only: Vec<InstanceId>,
}

impl FolderRecord {
    /// Whether `instance` sees the folder and may change it.
    pub fn can_write(&self, instance: InstanceId) -> bool {
        self.instances.contains(&instance) && !self.read_only.contains(&instance)
    }

    /// The accounts that may change the folder.
    pub fn writers(&self) -> impl Iterator<Item = InstanceId> + '_ {
        self.instances
            .iter()
            .copied()
            .filter(|instance| !self.read_only.contains(instance))
    }
}

/// The collaboration task that changed an account's access to a folder
/// (`docs/delegation.md`〈自動共用資料夾〉).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskShare {
    /// The account of the goal's lead when an account leads it, else the account itself.
    pub leader: InstanceId,
    /// The task's id, and its title then: people never read its number. Shares recorded
    /// before titles were kept hold the number (`T-0012`) instead.
    pub job: String,
    pub label: String,
}

/// What a task changed about an account's access to a folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskChange {
    /// It let the account see and change the folder.
    Shared,
    /// It let an account that only read the folder change it.
    MadeWritable,
}

impl TaskChange {
    fn as_str(self) -> &'static str {
        match self {
            Self::Shared => "shared",
            Self::MadeWritable => "writable",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        match text {
            "shared" => Some(Self::Shared),
            "writable" => Some(Self::MadeWritable),
            _ => None,
        }
    }
}

/// An account's access to a folder as a task left it, while the account keeps it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderTaskShare {
    pub folder: FolderId,
    pub instance: InstanceId,
    pub change: TaskChange,
    pub task: TaskShare,
    pub at: Timestamp,
}

/// Who may see a folder, and which of them only read it.
#[derive(Debug, Default)]
struct Access {
    instances: Vec<InstanceId>,
    read_only: Vec<InstanceId>,
}

impl Store {
    /// All shared folders, sorted by path.
    pub fn list_folders(&self) -> Result<Vec<FolderRecord>, StoreError> {
        let mut statement = self
            .conn
            .prepare(&format!("SELECT {COLUMNS} FROM folders ORDER BY path"))?;
        let folders: Vec<Folder> = statement
            .query_map([], folder_from_row)?
            .collect::<Result<_, _>>()?;
        let mut access = all_access(&self.conn)?;
        Ok(folders
            .into_iter()
            .map(|folder| {
                let Access {
                    instances,
                    read_only,
                } = access.remove(&folder.id).unwrap_or_default();
                FolderRecord {
                    folder,
                    instances,
                    read_only,
                }
            })
            .collect())
    }

    pub fn folder(&self, id: FolderId) -> Result<Option<FolderRecord>, StoreError> {
        self.folder_where("id = ?1", id.to_string())
    }

    pub fn folder_by_path(&self, path: &str) -> Result<Option<FolderRecord>, StoreError> {
        self.folder_where("path = ?1", path.to_owned())
    }

    fn folder_where(
        &self,
        condition: &str,
        value: String,
    ) -> Result<Option<FolderRecord>, StoreError> {
        let folder = self
            .conn
            .query_row(
                &format!("SELECT {COLUMNS} FROM folders WHERE {condition}"),
                [value],
                folder_from_row,
            )
            .optional()?;
        folder
            .map(|folder| {
                let Access {
                    instances,
                    read_only,
                } = folder_access(&self.conn, folder.id)?;
                Ok(FolderRecord {
                    folder,
                    instances,
                    read_only,
                })
            })
            .transpose()
    }

    pub fn folder_count(&self) -> Result<usize, StoreError> {
        let count: u32 = self
            .conn
            .query_row("SELECT count(*) FROM folders", [], |row| row.get(0))?;
        Ok(count as usize)
    }

    /// Shares `folder` with `instances`; those also in `read_only` only read it.
    pub fn create_folder(
        &mut self,
        folder: &Folder,
        instances: &[InstanceId],
        read_only: &[InstanceId],
    ) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        insert(&tx, folder)?;
        grant(&tx, folder.id, instances, read_only, folder.created_at)?;
        tx.commit()?;
        Ok(())
    }

    /// Shares `folder` in place of the `replaced` folders inside it, in one transaction so
    /// shared folders never overlap. Their access rows go with them; the caller passes the
    /// merged access in `instances`, and in `read_only` the accounts that only read it.
    pub fn replace_folders(
        &mut self,
        folder: &Folder,
        instances: &[InstanceId],
        replaced: &[FolderId],
        read_only: &[InstanceId],
    ) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        for id in replaced {
            if tx.execute("DELETE FROM folders WHERE id = ?1", [id.to_string()])? == 0 {
                return Err(not_found(*id));
            }
        }
        insert(&tx, folder)?;
        grant(&tx, folder.id, instances, read_only, folder.created_at)?;
        tx.commit()?;
        Ok(())
    }

    /// Lets more accounts see and change a folder; the accounts that see it already keep
    /// what they may do.
    pub fn grant_folder_access(
        &mut self,
        id: FolderId,
        instances: &[InstanceId],
        granted_at: Timestamp,
    ) -> Result<(), StoreError> {
        self.add_folder_access(id, instances, &[], granted_at)
    }

    /// Lets more accounts see a folder and only read it; the accounts that see it already keep
    /// what they may do.
    pub fn grant_folder_reading(
        &mut self,
        id: FolderId,
        instances: &[InstanceId],
        granted_at: Timestamp,
    ) -> Result<(), StoreError> {
        self.add_folder_access(id, instances, instances, granted_at)
    }

    fn add_folder_access(
        &mut self,
        id: FolderId,
        instances: &[InstanceId],
        read_only: &[InstanceId],
        granted_at: Timestamp,
    ) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        ensure_exists(&tx, id)?;
        grant(&tx, id, instances, read_only, granted_at)?;
        tx.commit()?;
        Ok(())
    }

    /// Replaces the set of accounts that may see a folder. The accounts that keep their access
    /// keep what they may do; the new ones may change it.
    pub fn set_folder_access(
        &mut self,
        id: FolderId,
        instances: &[InstanceId],
        granted_at: Timestamp,
    ) -> Result<(), StoreError> {
        self.replace_folder_access(id, instances, &[], granted_at)
    }

    /// Replaces the set of accounts that may see a folder. The accounts that keep their access
    /// keep what they may do; the new ones only read it.
    pub fn set_folder_access_reading(
        &mut self,
        id: FolderId,
        instances: &[InstanceId],
        granted_at: Timestamp,
    ) -> Result<(), StoreError> {
        self.replace_folder_access(id, instances, instances, granted_at)
    }

    fn replace_folder_access(
        &mut self,
        id: FolderId,
        instances: &[InstanceId],
        read_only: &[InstanceId],
        granted_at: Timestamp,
    ) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        ensure_exists(&tx, id)?;
        let kept: Vec<String> = instances.iter().map(ToString::to_string).collect();
        let current = folder_access(&tx, id)?.instances;
        for instance in current {
            if !kept.contains(&instance.to_string()) {
                tx.execute(
                    "DELETE FROM folder_access WHERE folder_id = ?1 AND instance_id = ?2",
                    [id.to_string(), instance.to_string()],
                )?;
            }
        }
        grant(&tx, id, instances, read_only, granted_at)?;
        tx.commit()?;
        Ok(())
    }

    /// Makes the folder read-only for `instance`, or lets it change the folder again. The
    /// account must be able to see the folder. The user decided: a task that let the account
    /// change the folder no longer says so.
    pub fn set_folder_read_only(
        &mut self,
        id: FolderId,
        instance: InstanceId,
        read_only: bool,
    ) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        ensure_exists(&tx, id)?;
        let changed = tx.execute(
            "UPDATE folder_access SET is_read_only = ?3, \
             task_change = CASE task_change WHEN 'writable' THEN NULL ELSE task_change END, \
             task_leader = CASE task_change WHEN 'writable' THEN NULL ELSE task_leader END, \
             task_job = CASE task_change WHEN 'writable' THEN NULL ELSE task_job END, \
             task_label = CASE task_change WHEN 'writable' THEN NULL ELSE task_label END, \
             task_at = CASE task_change WHEN 'writable' THEN NULL ELSE task_at END \
             WHERE folder_id = ?1 AND instance_id = ?2",
            params![id.to_string(), instance.to_string(), read_only],
        )?;
        if changed == 0 {
            return Err(StoreError::NotShared {
                folder: id.to_string(),
                instance: instance.to_string(),
            });
        }
        tx.commit()?;
        Ok(())
    }

    /// Lets `instance` see and change the folder for a task, noting which task: an account that
    /// does not see it gets it, one that only reads it may change it. `None` when the account
    /// may change it already, which stays as it was.
    pub fn share_folder_for_task(
        &mut self,
        id: FolderId,
        instance: InstanceId,
        task: &TaskShare,
        at: Timestamp,
    ) -> Result<Option<TaskChange>, StoreError> {
        let tx = self.conn.transaction()?;
        ensure_exists(&tx, id)?;
        let is_read_only: Option<bool> = tx
            .query_row(
                "SELECT is_read_only FROM folder_access WHERE folder_id = ?1 AND instance_id = ?2",
                [id.to_string(), instance.to_string()],
                |row| row.get(0),
            )
            .optional()?;
        let change = match is_read_only {
            Some(false) => return Ok(None),
            Some(true) => TaskChange::MadeWritable,
            None => TaskChange::Shared,
        };
        let values = params![
            id.to_string(),
            instance.to_string(),
            millis(at),
            change.as_str(),
            task.leader.to_string(),
            task.job,
            task.label,
        ];
        match change {
            TaskChange::Shared => tx.execute(
                "INSERT INTO folder_access (folder_id, instance_id, granted_at, is_read_only, \
                 task_change, task_leader, task_job, task_label, task_at) \
                 VALUES (?1, ?2, ?3, 0, ?4, ?5, ?6, ?7, ?3)",
                values,
            )?,
            TaskChange::MadeWritable => tx.execute(
                "UPDATE folder_access SET is_read_only = 0, task_change = ?4, task_leader = ?5, \
                 task_job = ?6, task_label = ?7, task_at = ?3 \
                 WHERE folder_id = ?1 AND instance_id = ?2",
                values,
            )?,
        };
        tx.commit()?;
        Ok(Some(change))
    }

    /// The accounts whose access to a folder a task changed, and how, while they keep it.
    pub fn folder_task_shares(&self) -> Result<Vec<FolderTaskShare>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT folder_id, instance_id, task_change, task_leader, task_job, task_label, \
             task_at FROM folder_access WHERE task_change IS NOT NULL \
             ORDER BY folder_id, instance_id",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(FolderTaskShare {
                folder: parsed(row, "folder_id", str::parse::<FolderId>)?,
                instance: parsed(row, "instance_id", str::parse::<InstanceId>)?,
                change: parsed(row, "task_change", |text| {
                    TaskChange::parse(text).ok_or(UnknownTaskChange)
                })?,
                task: TaskShare {
                    leader: parsed(row, "task_leader", str::parse::<InstanceId>)?,
                    job: row.get("task_job")?,
                    label: row.get("task_label")?,
                },
                at: timestamp(row, "task_at")?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Accepts whatever folder now sits at the stored path.
    pub fn update_folder_identity(
        &mut self,
        id: FolderId,
        identity: FolderIdentity,
    ) -> Result<(), StoreError> {
        let changed = self.conn.execute(
            "UPDATE folders SET file_id = ?2, birth_ns = ?3 WHERE id = ?1",
            params![
                id.to_string(),
                identity.file_id.to_string(),
                identity.birth_ns
            ],
        )?;
        if changed == 0 {
            return Err(not_found(id));
        }
        Ok(())
    }

    /// Removes a folder; its access rows go with it.
    pub fn delete_folder(&mut self, id: FolderId) -> Result<(), StoreError> {
        if self
            .conn
            .execute("DELETE FROM folders WHERE id = ?1", [id.to_string()])?
            == 0
        {
            return Err(not_found(id));
        }
        Ok(())
    }
}

/// Adds the record's accounts to the folder at its path, sharing the folder first when no
/// folder has that path. An existing folder keeps its id and identity, and the accounts that
/// see it already keep what they may do; the added ones only read it if the record says so.
pub(crate) fn merge(
    conn: &Connection,
    record: &FolderRecord,
    granted_at: Timestamp,
) -> Result<(), StoreError> {
    let existing = conn
        .query_row(
            "SELECT id FROM folders WHERE path = ?1",
            [&record.folder.path],
            |row| parsed(row, "id", str::parse::<FolderId>),
        )
        .optional()?;
    let id = match existing {
        Some(id) => id,
        None => {
            insert(conn, &record.folder)?;
            record.folder.id
        }
    };
    grant(conn, id, &record.instances, &record.read_only, granted_at)
}

fn insert(conn: &Connection, folder: &Folder) -> Result<(), StoreError> {
    conn.execute(
        &format!("INSERT INTO folders ({COLUMNS}) VALUES (?1, ?2, ?3, ?4, ?5)"),
        params![
            folder.id.to_string(),
            folder.path,
            folder.identity.file_id.to_string(),
            folder.identity.birth_ns,
            millis(folder.created_at),
        ],
    )?;
    Ok(())
}

/// Lets `instances` see the folder; those in `read_only` only read it. Accounts that see it
/// already are left as they are.
fn grant(
    conn: &Connection,
    id: FolderId,
    instances: &[InstanceId],
    read_only: &[InstanceId],
    granted_at: Timestamp,
) -> Result<(), StoreError> {
    let mut statement = conn.prepare(
        "INSERT OR IGNORE INTO folder_access (folder_id, instance_id, granted_at, is_read_only) \
         VALUES (?1, ?2, ?3, ?4)",
    )?;
    for instance in instances {
        statement.execute(params![
            id.to_string(),
            instance.to_string(),
            millis(granted_at),
            read_only.contains(instance),
        ])?;
    }
    Ok(())
}

fn ensure_exists(conn: &Connection, id: FolderId) -> Result<(), StoreError> {
    let exists: bool = conn.query_row(
        "SELECT count(*) > 0 FROM folders WHERE id = ?1",
        [id.to_string()],
        |row| row.get(0),
    )?;
    if exists { Ok(()) } else { Err(not_found(id)) }
}

fn folder_access(conn: &Connection, id: FolderId) -> Result<Access, StoreError> {
    let mut statement = conn.prepare(
        "SELECT instance_id, is_read_only FROM folder_access WHERE folder_id = ?1 \
         ORDER BY instance_id",
    )?;
    let rows = statement.query_map([id.to_string()], |row| {
        Ok((
            parsed(row, "instance_id", str::parse::<InstanceId>)?,
            row.get::<_, bool>("is_read_only")?,
        ))
    })?;
    let mut access = Access::default();
    for row in rows {
        let (instance, is_read_only) = row?;
        add(&mut access, instance, is_read_only);
    }
    Ok(access)
}

fn all_access(conn: &Connection) -> Result<BTreeMap<FolderId, Access>, StoreError> {
    let mut statement = conn.prepare(
        "SELECT folder_id, instance_id, is_read_only FROM folder_access \
         ORDER BY folder_id, instance_id",
    )?;
    let rows = statement.query_map([], |row| {
        Ok((
            parsed(row, "folder_id", str::parse::<FolderId>)?,
            parsed(row, "instance_id", str::parse::<InstanceId>)?,
            row.get::<_, bool>("is_read_only")?,
        ))
    })?;
    let mut access: BTreeMap<FolderId, Access> = BTreeMap::new();
    for row in rows {
        let (folder, instance, is_read_only) = row?;
        add(access.entry(folder).or_default(), instance, is_read_only);
    }
    Ok(access)
}

fn add(access: &mut Access, instance: InstanceId, is_read_only: bool) {
    if is_read_only {
        access.read_only.push(instance);
    }
    access.instances.push(instance);
}

#[derive(Debug, thiserror::Error)]
#[error("unknown task change")]
struct UnknownTaskChange;

fn not_found(id: FolderId) -> StoreError {
    StoreError::NotFound {
        what: "folder",
        id: id.to_string(),
    }
}

fn folder_from_row(row: &Row<'_>) -> rusqlite::Result<Folder> {
    Ok(Folder {
        id: parsed(row, "id", str::parse::<FolderId>)?,
        path: row.get("path")?,
        identity: FolderIdentity {
            file_id: parsed(row, "file_id", str::parse::<u64>)?,
            birth_ns: row.get("birth_ns")?,
        },
        created_at: timestamp(row, "created_at")?,
    })
}
