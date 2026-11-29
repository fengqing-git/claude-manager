//! Persistent rules that cut every direct connection of the account browser's program. All its
//! traffic goes through a private pipe to the daemon; no rule here permits anything.

use std::ffi::OsStr;
use std::io;
use std::path::Path;
use std::ptr::slice_from_raw_parts;

use windows_sys::Win32::NetworkManagement::WindowsFilteringPlatform::*;
use windows_sys::core::GUID;

use super::owned::{AppId, Owner, add_filter, install_provider, layer_key, same_guid};
use super::{Engine, check, open};
use crate::linux_network_policy::{DENIED_LAYERS, Layer, browser_deny_key};
use crate::windows::files;

mod inventory;
mod reconcile;
mod startup;
pub(in crate::windows) use startup::{bfe_dependencies, requires_bfe};

const OWNER: Owner = Owner {
    provider: GUID::from_u128(0x7a1f0c52_3b64_4e8d_9c21_5d0e8f6ab347),
    sublayer: GUID::from_u128(0x2e94c7d1_86a0_4b3f_a15c_c83d07f2e916),
    name: "Claude Manager account browser",
};

/// Makes sure `program` cannot connect anywhere itself, and proves it from what BFE now holds.
pub(in crate::windows) fn isolate(program: &Path) -> io::Result<()> {
    isolate_owned(program, &OWNER)
}

pub(in crate::windows) fn prepare_startup(
    release: &crate::windows::InstalledRelease,
) -> io::Result<()> {
    startup::prepare(&release.root, &release.manifest, isolate)
}

fn isolate_owned(program: &Path, owner: &Owner) -> io::Result<()> {
    let app = AppId::read(program)?;
    let engine = open(false)?;
    install_provider(&engine, owner)?;
    let transaction = inventory::Transaction::begin(&engine)?;
    reconcile_current(&engine, owner, &app)?;
    transaction.commit()
}

fn current_keys(app: &AppId) -> [u128; 6] {
    DENIED_LAYERS.map(|layer| inventory::number(key_bytes(app.bytes(), layer)))
}

fn reconcile_current(engine: &Engine, owner: &Owner, app: &AppId) -> io::Result<()> {
    let keys = current_keys(app);
    let plan = reconcile::plan(&inventory::scan(engine, owner, app)?, keys)?;
    let name = files::wide(OsStr::new("Claude Manager account browser blocked traffic"))?;
    for (index, layer) in DENIED_LAYERS.into_iter().enumerate() {
        if plan.keep[index] {
            continue;
        }
        let key = key_bytes(app.bytes(), layer);
        if plan.remove.contains(&keys[index]) {
            // SAFETY: the transaction's inventory checked this key's provider, sublayer and AppID.
            check(unsafe { FwpmFilterDeleteByKey0(engine.0, &key) })?;
        }
        add_filter(
            engine,
            owner,
            layer_key(layer),
            key,
            &mut [app.condition()],
            false,
            &name,
        )?;
    }
    for retired in plan.remove {
        if !keys.contains(&retired) {
            // SAFETY: only verified owned old keys are removed, after all current blocks exist.
            check(unsafe { FwpmFilterDeleteByKey0(engine.0, &GUID::from_u128(retired)) })?;
        }
    }
    verify(engine, owner, app)
}

fn key_bytes(app: &[u8], layer: Layer) -> GUID {
    GUID::from_u128(u128::from_le_bytes(browser_deny_key(app, layer)))
}

/// Every layer holds the exact persistent, enabled block for exactly this program.
fn verify(engine: &Engine, owner: &Owner, app: &AppId) -> io::Result<()> {
    let plan = reconcile::plan(&inventory::scan(engine, owner, app)?, current_keys(app))?;
    if plan.keep != [true; 6] || !plan.remove.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "browser network inventory differs from its policy",
        ));
    }
    Ok(())
}

fn is_exact_block(filter: &FWPM_FILTER0, owner: &Owner, layer: Layer, app: &[u8]) -> bool {
    if filter.flags & FWPM_FILTER_FLAG_PERSISTENT == 0
        || filter.flags & FWPM_FILTER_FLAG_DISABLED != 0
        || filter.action.r#type != FWP_ACTION_BLOCK
        || filter.numFilterConditions != 1
        || filter.filterCondition.is_null()
        || filter.providerKey.is_null()
        || !same_guid(filter.layerKey, layer_key(layer))
        || !same_guid(filter.subLayerKey, owner.sublayer)
    {
        return false;
    }
    // SAFETY: checked non-null, and BFE returned this provider key with the filter.
    if !same_guid(unsafe { *filter.providerKey }, owner.provider) {
        return false;
    }
    // SAFETY: the filter holds exactly one condition, checked above.
    let condition = unsafe { &*filter.filterCondition };
    if !same_guid(condition.fieldKey, FWPM_CONDITION_ALE_APP_ID)
        || condition.matchType != FWP_MATCH_EQUAL
        || condition.conditionValue.r#type != FWP_BYTE_BLOB_TYPE
    {
        return false;
    }
    // SAFETY: the condition's type says this union field is the live byte blob.
    let blob = unsafe { condition.conditionValue.Anonymous.byteBlob };
    if blob.is_null() {
        return false;
    }
    // SAFETY: checked non-null; BFE returned the blob with its size.
    let blob = unsafe { &*blob };
    !blob.data.is_null()
        // SAFETY: BFE returned this buffer with exactly this size.
        && unsafe { &*slice_from_raw_parts(blob.data, blob.size as usize) } == app
}

pub(super) fn remove_owned() -> io::Result<()> {
    super::remove_provider(OWNER.provider, OWNER.sublayer)
}

#[cfg(test)]
mod tests;
