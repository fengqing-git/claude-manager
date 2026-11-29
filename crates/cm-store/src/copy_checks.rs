//! Accounts imported by hand from a copy file, watched for as long as they exist in case they
//! hold a company-managed Claude seat the user may not copy, and the last list of such seats
//! (`docs/monitoring.md`, 「帳號副本」).

use cm_model::InstanceId;
use jiff::Timestamp;
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::convert::{millis, parsed};
use crate::error::StoreError;
use crate::{StagedRestore, Store};

/// An account imported from a copy file. Nothing removes it but deleting the account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CopyCheckRecord {
    /// It may start; `email` is the Claude address last seen in its Linux (or that the copy
    /// named), `None` while nobody is signed in.
    Watching {
        instance: InstanceId,
        email: Option<String>,
    },
    /// It holds the seat `email` and must not start.
    Blocked { instance: InstanceId, email: String },
}

impl CopyCheckRecord {
    pub fn instance(&self) -> InstanceId {
        match self {
            Self::Watching { instance, .. } | Self::Blocked { instance, .. } => *instance,
        }
    }

    fn columns(&self) -> (&'static str, Option<&str>) {
        match self {
            Self::Watching { email, .. } => ("watching", email.as_deref()),
            Self::Blocked { email, .. } => ("blocked", Some(email)),
        }
    }
}

/// The last list of seats the user may not copy: the server's salt and its hashes, each 64
/// lowercase hex digits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CopyRestrictionsRecord {
    pub salt: String,
    pub hashes: Vec<String>,
}

impl Store {
    pub fn copy_checks(&self) -> Result<Vec<CopyCheckRecord>, StoreError> {
        let mut statement = self
            .conn
            .prepare("SELECT instance_id, state, email FROM copy_checks ORDER BY created_at")?;
        let records = statement
            .query_map([], record_from_row)?
            .collect::<Result<_, _>>()?;
        Ok(records)
    }

    /// Writes what the watched account's check is now; an account that isn't watched stays so.
    pub fn save_copy_check(&mut self, record: &CopyCheckRecord) -> Result<(), StoreError> {
        let (state, email) = record.columns();
        self.conn.execute(
            "UPDATE copy_checks SET state = ?2, email = ?3 WHERE instance_id = ?1",
            params![record.instance().to_string(), state, email],
        )?;
        Ok(())
    }

    /// The last list kept, if one was ever fetched here.
    pub fn copy_restrictions(&self) -> Result<Option<CopyRestrictionsRecord>, StoreError> {
        let row = self
            .conn
            .query_row(
                "SELECT salt, hashes FROM copy_restrictions WHERE id = 1",
                [],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
            )
            .optional()?;
        let Some((salt, hashes)) = row else {
            return Ok(None);
        };
        if !is_digest(&salt) || !hashes.is_ascii() {
            return Err(StoreError::Corrupt("invalid copy restrictions"));
        }
        let hashes = hashes
            .as_bytes()
            .chunks(64)
            .map(|chunk| {
                let hash = std::str::from_utf8(chunk).unwrap_or_default();
                is_digest(hash)
                    .then(|| hash.to_owned())
                    .ok_or(StoreError::Corrupt("invalid copy restrictions"))
            })
            .collect::<Result<_, _>>()?;
        Ok(Some(CopyRestrictionsRecord { salt, hashes }))
    }

    /// Replaces the list kept.
    pub fn save_copy_restrictions(
        &mut self,
        record: &CopyRestrictionsRecord,
    ) -> Result<(), StoreError> {
        if !is_digest(&record.salt) || !record.hashes.iter().all(|hash| is_digest(hash)) {
            return Err(StoreError::Corrupt("invalid copy restrictions"));
        }
        self.conn.execute(
            "INSERT INTO copy_restrictions (id, salt, hashes, updated_at) VALUES (1, ?1, ?2, ?3) \
             ON CONFLICT (id) DO UPDATE SET salt = ?1, hashes = ?2, updated_at = ?3",
            params![
                record.salt,
                record.hashes.concat(),
                millis(Timestamp::now())
            ],
        )?;
        Ok(())
    }
}

impl StagedRestore<'_> {
    /// Records, before committing, that the account imported from a copy file is watched,
    /// with the address the copy named. An account watched already keeps its check.
    pub fn watch_copy(
        &mut self,
        instance: InstanceId,
        email: Option<&str>,
        now: Timestamp,
    ) -> Result<(), StoreError> {
        insert_watching(&self.tx, instance, email, now)
    }
}

fn insert_watching(
    conn: &Connection,
    instance: InstanceId,
    email: Option<&str>,
    now: Timestamp,
) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO copy_checks (instance_id, state, email, created_at) \
         VALUES (?1, 'watching', ?2, ?3) ON CONFLICT (instance_id) DO NOTHING",
        params![instance.to_string(), email, millis(now)],
    )?;
    Ok(())
}

fn record_from_row(row: &Row<'_>) -> rusqlite::Result<CopyCheckRecord> {
    let instance = parsed(row, "instance_id", str::parse::<InstanceId>)?;
    let state: String = row.get("state")?;
    let email: Option<String> = row.get("email")?;
    Ok(match (state.as_str(), email) {
        ("blocked", Some(email)) => CopyCheckRecord::Blocked { instance, email },
        (_, email) => CopyCheckRecord::Watching { instance, email },
    })
}

/// 64 lowercase hex digits.
fn is_digest(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}
