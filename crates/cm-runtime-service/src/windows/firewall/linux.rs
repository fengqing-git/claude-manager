use std::ffi::OsStr;
use std::io;
use std::path::Path;

use windows_sys::Win32::Foundation::FWP_E_FILTER_NOT_FOUND;
use windows_sys::Win32::NetworkManagement::WindowsFilteringPlatform::*;
use windows_sys::Win32::Security::{GetSecurityDescriptorLength, PSID};
use windows_sys::core::GUID;

use super::owned::{AppId, Owner, add_filter, install_provider, layer_key, transaction};
use super::{NetworkLease, check, number, open, random_key};
use crate::linux_network_policy::{DENIED_LAYERS, allows, deny_key};
use crate::windows::{files, identity, permissions::Descriptor};

const OWNER: Owner = Owner {
    provider: GUID::from_u128(0x1c3ea1b7_dbd5_4d1f_8658_8ac9b8400fd3),
    sublayer: GUID::from_u128(0xdbdaf894_e95d_4435_9560_7f17847aeb06),
    name: "Claude Manager Linux runtime",
};

pub(super) fn prepare(
    program: &Path,
    account_sid: PSID,
    label: &str,
    outbound: &[u16],
) -> io::Result<NetworkLease> {
    let rules = allows(outbound)?;
    let app = AppId::read(program)?;
    let account = identity::sid_text(account_sid)?;
    let descriptor = Descriptor::parse(&format!("O:SYG:SYD:(A;;CC;;;{account})"))?;
    // SAFETY: Descriptor owns the valid self-relative security descriptor.
    let mut security = FWP_BYTE_BLOB {
        size: unsafe { GetSecurityDescriptorLength(descriptor.0) },
        data: descriptor.0.cast(),
    };
    let engine = open(false)?;
    install_provider(&engine, &OWNER)?;
    let deny_name = files::wide(OsStr::new("Claude Manager Linux blocked QEMU traffic"))?;
    transaction(&engine, || {
        for layer in DENIED_LAYERS {
            let key = GUID::from_u128(u128::from_le_bytes(deny_key(app.bytes(), layer)));
            // SAFETY: these keys are scoped to the Linux provider's image/layer policy.
            let status = unsafe { FwpmFilterDeleteByKey0(engine.0, &key) };
            if status != 0 && status != FWP_E_FILTER_NOT_FOUND as u32 {
                check(status)?;
            }
            add_filter(
                &engine,
                &OWNER,
                layer_key(layer),
                key,
                &mut [app.condition()],
                false,
                &deny_name,
            )?;
        }
        Ok(())
    })?;
    let permitted = open(true)?;
    let name = files::wide(OsStr::new(&format!(
        "Claude Manager Linux {label} loopback"
    )))?;
    transaction(&permitted, || {
        for rule in rules {
            let mut conditions = [
                app.condition(),
                FWPM_FILTER_CONDITION0 {
                    fieldKey: FWPM_CONDITION_ALE_USER_ID,
                    matchType: FWP_MATCH_EQUAL,
                    conditionValue: FWP_CONDITION_VALUE0 {
                        r#type: FWP_SECURITY_DESCRIPTOR_TYPE,
                        Anonymous: FWP_CONDITION_VALUE0_0 { sd: &mut security },
                    },
                },
                number(
                    FWPM_CONDITION_IP_PROTOCOL,
                    FWP_UINT8,
                    u32::from(rule.protocol),
                ),
                number(
                    FWPM_CONDITION_IP_LOCAL_ADDRESS,
                    FWP_UINT32,
                    rule.local_address,
                ),
                number(
                    FWPM_CONDITION_IP_REMOTE_ADDRESS,
                    FWP_UINT32,
                    rule.remote_address,
                ),
                number(
                    FWPM_CONDITION_IP_REMOTE_PORT,
                    FWP_UINT16,
                    u32::from(rule.remote_port),
                ),
            ];
            add_filter(
                &permitted,
                &OWNER,
                layer_key(rule.layer),
                random_key()?,
                &mut conditions,
                true,
                &name,
            )?;
        }
        Ok(())
    })?;
    Ok(NetworkLease { _allows: permitted })
}

pub(super) fn remove_owned() -> io::Result<()> {
    super::remove_provider(OWNER.provider, OWNER.sublayer)
}
