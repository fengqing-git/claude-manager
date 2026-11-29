//! The WFP objects each kind of rule owns: its provider, sublayer, filters and transactions.

use std::ffi::OsStr;
use std::io;
use std::path::Path;
use std::ptr::{null_mut, slice_from_raw_parts};

use windows_sys::Win32::NetworkManagement::WindowsFilteringPlatform::*;
use windows_sys::core::GUID;

use super::{Engine, add_status, check, display};
use crate::linux_network_policy::{Layer, valid_sublayer};
use crate::protocol::SERVICE;
use crate::windows::files;

/// The fixed identity of one group of persistent rules.
pub(super) struct Owner {
    pub(super) provider: GUID,
    pub(super) sublayer: GUID,
    pub(super) name: &'static str,
}

pub(super) struct AppId(*mut FWP_BYTE_BLOB);
impl AppId {
    pub(super) fn read(program: &Path) -> io::Result<Self> {
        let name = files::wide(program.as_os_str())?;
        let mut pointer = null_mut();
        // SAFETY: the path is terminated and BFE allocates the returned AppID.
        check(unsafe { FwpmGetAppIdFromFileName0(name.as_ptr(), &mut pointer) })?;
        let id = Self(pointer);
        if pointer.is_null() {
            return Err(io::Error::other("missing application identity"));
        }
        // SAFETY: successful API returned a live FWP_BYTE_BLOB.
        let blob = unsafe { &*pointer };
        if blob.size == 0 || blob.size > 65536 || blob.data.is_null() {
            return Err(io::Error::other("invalid application identity"));
        }
        Ok(id)
    }

    pub(super) fn bytes(&self) -> &[u8] {
        // SAFETY: read validated the buffer and this owner retains the BFE allocation.
        unsafe { &*slice_from_raw_parts((*self.0).data, (*self.0).size as usize) }
    }

    pub(super) fn condition(&self) -> FWPM_FILTER_CONDITION0 {
        FWPM_FILTER_CONDITION0 {
            fieldKey: FWPM_CONDITION_ALE_APP_ID,
            matchType: FWP_MATCH_EQUAL,
            conditionValue: FWP_CONDITION_VALUE0 {
                r#type: FWP_BYTE_BLOB_TYPE,
                Anonymous: FWP_CONDITION_VALUE0_0 { byteBlob: self.0 },
            },
        }
    }
}
impl Drop for AppId {
    fn drop(&mut self) {
        // SAFETY: this pointer was allocated by BFE and is freed once.
        unsafe { FwpmFreeMemory0((&mut self.0 as *mut *mut FWP_BYTE_BLOB).cast()) };
    }
}

pub(super) fn transaction(
    engine: &Engine,
    operation: impl FnOnce() -> io::Result<()>,
) -> io::Result<()> {
    // SAFETY: this engine owns the transaction until commit or abort.
    check(unsafe { FwpmTransactionBegin0(engine.0, 0) })?;
    if let Err(error) = operation() {
        // SAFETY: only this engine's unfinished transaction is aborted.
        unsafe { FwpmTransactionAbort0(engine.0) };
        return Err(error);
    }
    // SAFETY: every filter was copied into the transaction before committing.
    check(unsafe { FwpmTransactionCommit0(engine.0) })
}

pub(super) fn install_provider(engine: &Engine, owner: &Owner) -> io::Result<()> {
    let name = files::wide(OsStr::new(owner.name))?;
    let service = files::wide(OsStr::new(SERVICE))?;
    let provider = FWPM_PROVIDER0 {
        providerKey: owner.provider,
        displayData: display(&name),
        flags: FWPM_PROVIDER_FLAG_PERSISTENT,
        serviceName: service.as_ptr().cast_mut(),
        ..Default::default()
    };
    // SAFETY: BFE copies the provider and terminated service name.
    add_status(unsafe { FwpmProviderAdd0(engine.0, &provider, null_mut()) })?;
    let mut provider_key = owner.provider;
    let sublayer = FWPM_SUBLAYER0 {
        subLayerKey: owner.sublayer,
        displayData: display(&name),
        flags: FWPM_SUBLAYER_FLAG_PERSISTENT,
        providerKey: &mut provider_key,
        weight: 0x7fff,
        ..Default::default()
    };
    // SAFETY: BFE copies the sublayer and provider association.
    add_status(unsafe { FwpmSubLayerAdd0(engine.0, &sublayer, null_mut()) })?;
    verify_provider(engine, owner, &service)
}

fn verify_provider(engine: &Engine, owner: &Owner, service: &[u16]) -> io::Result<()> {
    let mut provider = null_mut();
    // SAFETY: BFE owns and initializes the returned provider allocation.
    check(unsafe { FwpmProviderGetByKey0(engine.0, &owner.provider, &mut provider) })?;
    let valid = if provider.is_null() {
        false
    } else {
        // SAFETY: BFE returned a valid provider and its terminated service name.
        let provider = unsafe { &*provider };
        provider.flags & FWPM_PROVIDER_FLAG_PERSISTENT != 0
            && provider.flags & FWPM_PROVIDER_FLAG_DISABLED == 0
            && !provider.serviceName.is_null()
            && service
                .iter()
                .enumerate()
                .all(|(index, &unit)| unsafe { *provider.serviceName.add(index) } == unit)
    };
    // SAFETY: the BFE allocation is no longer borrowed.
    unsafe { FwpmFreeMemory0((&mut provider as *mut *mut FWPM_PROVIDER0).cast()) };
    if !valid {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "WFP provider is not bound to the runtime service",
        ));
    }
    let mut sublayer = null_mut();
    // SAFETY: BFE owns and initializes the returned sublayer allocation.
    check(unsafe { FwpmSubLayerGetByKey0(engine.0, &owner.sublayer, &mut sublayer) })?;
    let valid = if sublayer.is_null() {
        false
    } else {
        // SAFETY: BFE returned a valid sublayer and optional provider key.
        let sublayer = unsafe { &*sublayer };
        valid_sublayer(
            sublayer.flags & FWPM_SUBLAYER_FLAG_PERSISTENT != 0,
            !sublayer.providerKey.is_null()
                && same_guid(unsafe { *sublayer.providerKey }, owner.provider),
            sublayer.weight,
        )
    };
    // SAFETY: the BFE allocation is no longer borrowed.
    unsafe { FwpmFreeMemory0((&mut sublayer as *mut *mut FWPM_SUBLAYER0).cast()) };
    if valid {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "WFP sublayer differs from network policy",
        ))
    }
}

pub(super) fn same_guid(left: GUID, right: GUID) -> bool {
    left.data1 == right.data1
        && left.data2 == right.data2
        && left.data3 == right.data3
        && left.data4 == right.data4
}

pub(super) fn add_filter(
    engine: &Engine,
    owner: &Owner,
    layer: GUID,
    key: GUID,
    conditions: &mut [FWPM_FILTER_CONDITION0],
    permit: bool,
    name: &[u16],
) -> io::Result<()> {
    let mut provider = owner.provider;
    let mut weight = if permit { u64::MAX - 1 } else { 1 };
    let filter = FWPM_FILTER0 {
        filterKey: key,
        displayData: display(name),
        providerKey: &mut provider,
        layerKey: layer,
        subLayerKey: owner.sublayer,
        flags: if permit {
            0
        } else {
            FWPM_FILTER_FLAG_PERSISTENT
        },
        weight: FWP_VALUE0 {
            r#type: FWP_UINT64,
            Anonymous: FWP_VALUE0_0 {
                uint64: &mut weight,
            },
        },
        numFilterConditions: conditions.len() as u32,
        filterCondition: conditions.as_mut_ptr(),
        action: FWPM_ACTION0 {
            r#type: if permit {
                FWP_ACTION_PERMIT
            } else {
                FWP_ACTION_BLOCK
            },
            ..Default::default()
        },
        ..Default::default()
    };
    // SAFETY: all condition values and pointed-to data live until BFE copies them.
    check(unsafe { FwpmFilterAdd0(engine.0, &filter, null_mut(), null_mut()) })
}

pub(super) fn layer_key(layer: Layer) -> GUID {
    match layer {
        Layer::ConnectV4 => FWPM_LAYER_ALE_AUTH_CONNECT_V4,
        Layer::ConnectV6 => FWPM_LAYER_ALE_AUTH_CONNECT_V6,
        Layer::AcceptV4 => FWPM_LAYER_ALE_AUTH_RECV_ACCEPT_V4,
        Layer::AcceptV6 => FWPM_LAYER_ALE_AUTH_RECV_ACCEPT_V6,
        Layer::ListenV4 => FWPM_LAYER_ALE_AUTH_LISTEN_V4,
        Layer::ListenV6 => FWPM_LAYER_ALE_AUTH_LISTEN_V6,
    }
}
