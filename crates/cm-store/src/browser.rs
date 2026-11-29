use cm_model::{BrowserKeyId, InstanceId};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use zeroize::Zeroizing;

use crate::{Store, StoreError};

pub const BROWSER_FINGERPRINT_VERSION: u32 = 2;
pub const BROWSER_ENCRYPTION_VERSION: u32 = 1;

pub fn is_supported_browser_fingerprint_version(version: u32) -> bool {
    matches!(version, 1 | 2)
}

#[derive(Clone)]
pub struct BrowserIdentity {
    pub seed: Zeroizing<[u8; 32]>,
    pub algorithm_version: u32,
    pub encryption_version: u32,
    pub encryption_key_id: Option<BrowserKeyId>,
}

impl std::fmt::Debug for BrowserIdentity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BrowserIdentity")
            .field("algorithm_version", &self.algorithm_version)
            .field("encryption_version", &self.encryption_version)
            .finish_non_exhaustive()
    }
}

impl Store {
    pub fn browser_seed_is_in_use(&self, seed: &[u8; 32]) -> Result<bool, StoreError> {
        Ok(self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM browser_identities WHERE seed = ?1)",
            [seed.as_slice()],
            |row| row.get(0),
        )?)
    }

    pub fn browser_key_is_in_use(&self, key_id: BrowserKeyId) -> Result<bool, StoreError> {
        Ok(self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM browser_identities WHERE encryption_key_id = ?1)",
            [key_id.to_string()],
            |row| row.get(0),
        )?)
    }

    pub fn browser_identity(&self, id: InstanceId) -> Result<BrowserIdentity, StoreError> {
        let row: Option<(Vec<u8>, u32, u32, Option<String>)> = self
            .conn
            .query_row(
                "SELECT seed, algorithm_version, encryption_version, encryption_key_id FROM browser_identities WHERE instance_id = ?1",
                [id.to_string()],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .optional()?;
        let (seed, version, encryption_version, encryption_key_id) =
            row.ok_or(StoreError::Corrupt("browser identity missing"))?;
        let seed = Zeroizing::new(seed);
        let bytes: [u8; 32] = seed
            .as_slice()
            .try_into()
            .map_err(|_| StoreError::Corrupt("browser identity seed"))?;
        if !is_supported_browser_fingerprint_version(version) {
            return Err(StoreError::Corrupt("browser identity version"));
        }
        if encryption_version > BROWSER_ENCRYPTION_VERSION {
            return Err(StoreError::Corrupt("browser encryption version"));
        }
        let encryption_key_id = encryption_key_id
            .map(|id| id.parse::<BrowserKeyId>())
            .transpose()
            .map_err(|_| StoreError::Corrupt("browser key reference"))?;
        if (encryption_version == 0) != encryption_key_id.is_none()
            || encryption_key_id.is_some_and(|id| id.as_uuid().is_nil())
        {
            return Err(StoreError::Corrupt("browser key reference"));
        }
        Ok(BrowserIdentity {
            seed: Zeroizing::new(bytes),
            algorithm_version: version,
            encryption_version,
            encryption_key_id,
        })
    }
}

pub(crate) fn insert(conn: &Connection, id: InstanceId) -> Result<(), StoreError> {
    insert_with_version(conn, id, BROWSER_FINGERPRINT_VERSION)
}

fn insert_with_version(
    conn: &Connection,
    id: InstanceId,
    algorithm_version: u32,
) -> Result<(), StoreError> {
    let mut seed = Zeroizing::new([0_u8; 32]);
    getrandom::fill(seed.as_mut()).map_err(|_| StoreError::Random)?;
    conn.execute(
        "INSERT INTO browser_identities (instance_id, seed, algorithm_version) VALUES (?1, ?2, ?3)",
        params![id.to_string(), seed.as_slice(), algorithm_version],
    )?;
    Ok(())
}

pub(crate) fn migrate(tx: &Transaction<'_>) -> rusqlite_migration::HookResult {
    let ids = tx
        .prepare("SELECT id FROM instances")?
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    for id in ids {
        let id = id
            .parse()
            .map_err(|_| rusqlite_migration::HookError::Hook("invalid account id".into()))?;
        insert_with_version(tx, id, 1).map_err(|_| {
            rusqlite_migration::HookError::Hook("could not create browser identity".into())
        })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
