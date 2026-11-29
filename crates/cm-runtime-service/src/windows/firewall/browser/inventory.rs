use std::io;
use std::ptr::{null, null_mut, slice_from_raw_parts};

use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::NetworkManagement::WindowsFilteringPlatform::*;
use windows_sys::core::GUID;

use super::reconcile::{MAX_OWNED_RULES, Rule};
use super::{
    AppId, DENIED_LAYERS, Engine, Owner, check, is_exact_block, key_bytes, layer_key, same_guid,
};

const PAGE_SIZE: u32 = 128;
const MAX_PAGES: usize = 1024;

struct Allocation<T>(*mut T);
impl<T> Drop for Allocation<T> {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: each allocation is returned by BFE and freed exactly once.
            unsafe { FwpmFreeMemory0((&mut self.0 as *mut *mut T).cast()) };
        }
    }
}

struct Enumeration<'a> {
    engine: &'a Engine,
    handle: HANDLE,
}
impl Drop for Enumeration<'_> {
    fn drop(&mut self) {
        // SAFETY: the live engine owns this enumeration handle.
        unsafe { FwpmFilterDestroyEnumHandle0(self.engine.0, self.handle) };
    }
}

pub(super) struct Transaction<'a> {
    engine: &'a Engine,
    committed: bool,
}
impl<'a> Transaction<'a> {
    pub(super) fn begin(engine: &'a Engine) -> io::Result<Self> {
        // SAFETY: this non-dynamic engine has no other active transaction.
        check(unsafe { FwpmTransactionBegin0(engine.0, 0) })?;
        Ok(Self {
            engine,
            committed: false,
        })
    }

    pub(super) fn commit(mut self) -> io::Result<()> {
        // SAFETY: every change belongs to this active transaction.
        check(unsafe { FwpmTransactionCommit0(self.engine.0) })?;
        self.committed = true;
        Ok(())
    }
}
impl Drop for Transaction<'_> {
    fn drop(&mut self) {
        if !self.committed {
            // SAFETY: abort preserves the previously committed policy on every error path.
            unsafe { FwpmTransactionAbort0(self.engine.0) };
        }
    }
}

pub(super) fn number(key: GUID) -> u128 {
    (u128::from(key.data1) << 96)
        | (u128::from(key.data2) << 80)
        | (u128::from(key.data3) << 64)
        | u128::from(u64::from_be_bytes(key.data4))
}

pub(super) fn scan(engine: &Engine, owner: &Owner, app: &AppId) -> io::Result<Vec<Rule>> {
    let mut handle = null_mut();
    // SAFETY: NULL returns every filter, across all layers, including disabled/boot-time rules.
    // The explicit transaction makes this a current, stable inventory before any deletion.
    check(unsafe { FwpmFilterCreateEnumHandle0(engine.0, null(), &mut handle) })?;
    let enumeration = Enumeration { engine, handle };
    let mut owned = Vec::new();
    for _ in 0..MAX_PAGES {
        let mut filters = null_mut();
        let mut count = 0;
        // SAFETY: BFE returns at most PAGE_SIZE live filter pointers in one owned allocation.
        let status = unsafe {
            FwpmFilterEnum0(
                engine.0,
                enumeration.handle,
                PAGE_SIZE,
                &mut filters,
                &mut count,
            )
        };
        let page = Allocation(filters);
        check(status)?;
        if count > PAGE_SIZE || (count != 0 && page.0.is_null()) {
            return Err(io::Error::other("invalid browser filter enumeration"));
        }
        for index in 0..count {
            // SAFETY: count and the returned pointer array were checked above.
            let filter = unsafe { *page.0.add(index as usize) };
            if filter.is_null() {
                return Err(io::Error::other("missing enumerated browser filter"));
            }
            // SAFETY: the allocation retains this filter throughout the iteration.
            let filter = unsafe { &*filter };
            if let Some(rule) = owned_rule(filter, owner, app)? {
                if owned.len() == MAX_OWNED_RULES {
                    return Err(io::Error::other(
                        "browser rule inventory exceeded its bound",
                    ));
                }
                owned.push(rule);
            }
        }
        if count < PAGE_SIZE {
            return Ok(owned);
        }
    }
    Err(io::Error::other(
        "browser filter enumeration exceeded its bound",
    ))
}

pub(super) fn owned_rule(
    filter: &FWPM_FILTER0,
    owner: &Owner,
    app: &AppId,
) -> io::Result<Option<Rule>> {
    let own_provider = !filter.providerKey.is_null()
        // SAFETY: BFE owns this non-null provider key with the live filter.
        && same_guid(unsafe { *filter.providerKey }, owner.provider);
    let own_sublayer = same_guid(filter.subLayerKey, owner.sublayer);
    if !own_provider && !own_sublayer {
        return Ok(None);
    }
    if !own_provider || !own_sublayer {
        return Err(scope_error());
    }
    let layer = DENIED_LAYERS
        .iter()
        .position(|layer| same_guid(filter.layerKey, layer_key(*layer)))
        .ok_or_else(scope_error)?;
    let bytes = app_bytes(filter).ok_or_else(scope_error)?;
    if !same_guid(filter.filterKey, key_bytes(bytes, DENIED_LAYERS[layer])) {
        return Err(scope_error());
    }
    Ok(Some(Rule {
        key: number(filter.filterKey),
        layer,
        owned: true,
        exact: is_exact_block(filter, owner, DENIED_LAYERS[layer], app.bytes()),
    }))
}

fn app_bytes(filter: &FWPM_FILTER0) -> Option<&[u8]> {
    if filter.numFilterConditions != 1 || filter.filterCondition.is_null() {
        return None;
    }
    // SAFETY: BFE returned exactly one live condition, checked above.
    let condition = unsafe { &*filter.filterCondition };
    if !same_guid(condition.fieldKey, FWPM_CONDITION_ALE_APP_ID)
        || condition.matchType != FWP_MATCH_EQUAL
        || condition.conditionValue.r#type != FWP_BYTE_BLOB_TYPE
    {
        return None;
    }
    // SAFETY: the union's checked tag identifies a byte blob.
    let blob = unsafe { condition.conditionValue.Anonymous.byteBlob };
    if blob.is_null() {
        return None;
    }
    // SAFETY: the live condition owns this checked non-null blob.
    let blob = unsafe { &*blob };
    if blob.data.is_null() || blob.size < 2 || blob.size > 65536 || !blob.size.is_multiple_of(2) {
        return None;
    }
    // SAFETY: BFE provided this bounded buffer for the lifetime of the filter.
    Some(unsafe { &*slice_from_raw_parts(blob.data, blob.size as usize) })
}

fn scope_error() -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        "browser rule is outside its exact owned policy",
    )
}
