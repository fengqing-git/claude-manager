#![allow(unsafe_code)]

pub(super) mod browser;
mod linux;
mod owned;

use std::io;
use std::path::Path;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{FWP_E_ALREADY_EXISTS, HANDLE};
use windows_sys::Win32::NetworkManagement::WindowsFilteringPlatform::*;
use windows_sys::Win32::Security::PSID;
use windows_sys::core::GUID;

use crate::firewall_names::session_name;

struct Engine(HANDLE);
// SAFETY: WFP engine handles are process-wide RPC handles; ownership is moved, never shared.
unsafe impl Send for Engine {}
impl Drop for Engine {
    fn drop(&mut self) {
        // SAFETY: this handle is owned and closed exactly once.
        unsafe { FwpmEngineClose0(self.0) };
    }
}

pub(super) struct NetworkLease {
    _allows: Engine,
}

impl NetworkLease {
    pub(super) fn linux(
        program: &Path,
        account_sid: PSID,
        label: &str,
        outbound: &[u16],
    ) -> io::Result<Self> {
        linux::prepare(program, account_sid, label, outbound)
    }
}

fn layers() -> [GUID; 6] {
    [
        FWPM_LAYER_ALE_AUTH_CONNECT_V4,
        FWPM_LAYER_ALE_AUTH_CONNECT_V6,
        FWPM_LAYER_ALE_AUTH_RECV_ACCEPT_V4,
        FWPM_LAYER_ALE_AUTH_RECV_ACCEPT_V6,
        FWPM_LAYER_ALE_AUTH_LISTEN_V4,
        FWPM_LAYER_ALE_AUTH_LISTEN_V6,
    ]
}

fn open(dynamic: bool) -> io::Result<Engine> {
    let mut handle = null_mut();
    let name = session_name();
    let session = FWPM_SESSION0 {
        displayData: display(&name),
        flags: if dynamic {
            FWPM_SESSION_FLAG_DYNAMIC
        } else {
            0
        },
        ..Default::default()
    };
    // SAFETY: a null server selects the local BFE; RPC_C_AUTHN_WINNT authenticates this service.
    check(unsafe { FwpmEngineOpen0(null(), 10, null(), &session, &mut handle) })?;
    Ok(Engine(handle))
}

fn display(name: &[u16]) -> FWPM_DISPLAY_DATA0 {
    FWPM_DISPLAY_DATA0 {
        name: name.as_ptr().cast_mut(),
        description: null_mut(),
    }
}

fn number(key: GUID, kind: i32, value: u32) -> FWPM_FILTER_CONDITION0 {
    let number = match kind {
        FWP_UINT8 => FWP_CONDITION_VALUE0_0 { uint8: value as u8 },
        FWP_UINT16 => FWP_CONDITION_VALUE0_0 {
            uint16: value as u16,
        },
        _ => FWP_CONDITION_VALUE0_0 { uint32: value },
    };
    FWPM_FILTER_CONDITION0 {
        fieldKey: key,
        matchType: FWP_MATCH_EQUAL,
        conditionValue: FWP_CONDITION_VALUE0 {
            r#type: kind,
            Anonymous: number,
        },
    }
}

fn random_key() -> io::Result<GUID> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(io::Error::other)?;
    Ok(GUID::from_u128(u128::from_le_bytes(bytes)))
}

fn check(status: u32) -> io::Result<()> {
    if status == 0 {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(status as i32))
    }
}

fn add_status(status: u32) -> io::Result<()> {
    if status == FWP_E_ALREADY_EXISTS as u32 {
        Ok(())
    } else {
        check(status)
    }
}

pub(super) fn remove_owned() -> io::Result<()> {
    let linux = linux::remove_owned();
    let browser = browser::remove_owned();
    linux.and(browser)
}

fn remove_provider(provider: GUID, sublayer: GUID) -> io::Result<()> {
    let engine = open(false)?;
    let mut existing = null_mut();
    // SAFETY: this query is scoped to one provider owned by this application.
    let status = unsafe { FwpmProviderGetByKey0(engine.0, &provider, &mut existing) };
    if status == windows_sys::Win32::Foundation::FWP_E_PROVIDER_NOT_FOUND as u32 {
        return Ok(());
    }
    check(status)?;
    // SAFETY: BFE allocated the returned provider and it is no longer borrowed.
    unsafe { FwpmFreeMemory0((&mut existing as *mut *mut FWPM_PROVIDER0).cast()) };
    for layer in layers() {
        let mut provider = provider;
        let template = FWPM_FILTER_ENUM_TEMPLATE0 {
            providerKey: &mut provider,
            layerKey: layer,
            actionMask: u32::MAX,
            ..Default::default()
        };
        let mut handle = null_mut();
        // SAFETY: filter enumeration is scoped to our fixed provider and each known layer.
        check(unsafe { FwpmFilterCreateEnumHandle0(engine.0, &template, &mut handle) })?;
        let result = (|| {
            for _ in 0..1024 {
                let mut filters = null_mut();
                let mut count = 0;
                // SAFETY: initialized outputs receive at most 128 filter pointers.
                check(unsafe { FwpmFilterEnum0(engine.0, handle, 128, &mut filters, &mut count) })?;
                if count > 128 || (count != 0 && filters.is_null()) {
                    return Err(io::Error::other("invalid filter enumeration"));
                }
                let mut ids = Vec::new();
                for index in 0..count {
                    // SAFETY: returned array and objects remain owned until FwpmFreeMemory0.
                    ids.push(unsafe { (**filters.add(index as usize)).filterId });
                }
                // SAFETY: FwpmFilterEnum0 transferred this allocation to the caller.
                unsafe { FwpmFreeMemory0((&mut filters as *mut *mut *mut FWPM_FILTER0).cast()) };
                for id in ids {
                    // SAFETY: each id was enumerated from our own provider and layer.
                    check(unsafe { FwpmFilterDeleteById0(engine.0, id) })?;
                }
                if count == 0 {
                    return Ok(());
                }
            }
            Err(io::Error::other("filter cleanup exceeded bound"))
        })();
        // SAFETY: the owned enumeration handle is no longer in use.
        unsafe { FwpmFilterDestroyEnumHandle0(engine.0, handle) };
        result?;
    }
    // SAFETY: only the two fixed provider-owned identifiers are removed.
    let layer = unsafe { FwpmSubLayerDeleteByKey0(engine.0, &sublayer) };
    if layer != 0 && layer != windows_sys::Win32::Foundation::FWP_E_SUBLAYER_NOT_FOUND as u32 {
        check(layer)?;
    }
    // SAFETY: provider deletion follows deletion of all owned dependents.
    let provider = unsafe { FwpmProviderDeleteByKey0(engine.0, &provider) };
    if provider != 0 && provider != windows_sys::Win32::Foundation::FWP_E_PROVIDER_NOT_FOUND as u32
    {
        check(provider)?;
    }
    Ok(())
}
