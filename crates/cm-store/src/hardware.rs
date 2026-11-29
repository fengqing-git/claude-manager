//! Storing the machine profile each account's Linux presents.

use cm_model::{HardwareArch, HardwareProfile, InstanceId, legacy_mac};
use rusqlite::{Transaction, params};
use rusqlite_migration::{HookError, HookResult};

use crate::error::StoreError;

/// Serializes a validated profile for its column.
pub(crate) fn encode(profile: &HardwareProfile) -> String {
    serde_json::to_string(profile).expect("a hardware profile always serializes")
}

/// Reads a profile back; a profile this build cannot trust is a corrupt row, not a default.
pub(crate) fn decode(text: &str) -> Result<HardwareProfile, StoreError> {
    let profile: HardwareProfile =
        serde_json::from_str(text).map_err(|_| StoreError::Corrupt("hardware profile"))?;
    profile
        .validate()
        .map_err(|_| StoreError::Corrupt("hardware profile"))?;
    Ok(profile)
}

/// Gives accounts created before profiles existed one, without touching their MAC address:
/// their seed already pins it.
pub(crate) fn migrate(tx: &Transaction<'_>) -> HookResult {
    let accounts: Vec<(String, u32)> = tx
        .prepare(
            "SELECT id, memory_mib FROM instances WHERE hardware = '' ORDER BY sort_order, slot",
        )?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<_, _>>()?;
    let mut taken: Vec<String> = Vec::new();
    for (id, memory_mib) in accounts {
        id.parse::<InstanceId>()
            .map_err(|_| HookError::Hook("invalid account id".into()))?;
        let mut seed = [0u8; 32];
        getrandom::fill(&mut seed)
            .map_err(|_| HookError::Hook("no randomness for hardware profiles".into()))?;
        let mut profile =
            HardwareProfile::generate_for(HardwareArch::host(), seed, &taken, memory_mib)
                .map_err(|_| HookError::Hook("could not generate a hardware profile".into()))?;
        profile.nic.mac = legacy_mac(&id);
        profile
            .validate()
            .map_err(|_| HookError::Hook("generated an invalid hardware profile".into()))?;
        taken.push(profile.preset.clone());
        tx.execute(
            "UPDATE instances SET hardware = ?2 WHERE id = ?1",
            params![id, encode(&profile)],
        )?;
    }
    Ok(())
}
