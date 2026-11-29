//! The catalog of real machines, and the profiles built from it.

use std::sync::OnceLock;

use cm_model::{HardwareArch, HardwareProfile, HostIdentity, PresetSummary};
use cm_proto::ApiError;

use crate::errors::{api, internal};

/// How many times a profile is drawn before an address collision is treated as impossible.
const ATTEMPTS: u8 = 16;

pub(crate) fn presets() -> Result<Vec<PresetSummary>, ApiError> {
    cm_model::preset_summaries(HardwareArch::host()).map_err(api)
}

/// A new profile for an account that does not have one yet, preferring machines no other
/// account uses and never reusing another account's network address.
pub(crate) fn generate(
    taken_presets: &[String],
    taken_macs: &[String],
    memory_mib: u32,
) -> Result<HardwareProfile, ApiError> {
    let mut base = [0u8; 32];
    getrandom::fill(&mut base)
        .map_err(|error| internal("no randomness for a hardware profile", &error))?;
    generate_avoiding(base, taken_presets, taken_macs, memory_mib)
}

pub(crate) fn generate_new(
    existing: &[HardwareProfile],
    memory_mib: u32,
) -> Result<HardwareProfile, ApiError> {
    let mut base = [0u8; 32];
    getrandom::fill(&mut base)
        .map_err(|error| internal("no randomness for a hardware profile", &error))?;
    for attempt in 0..ATTEMPTS {
        let mut seed = base;
        seed[0] ^= attempt;
        let profile =
            HardwareProfile::generate_new(HardwareArch::host(), seed, existing, memory_mib)
                .map_err(api)?;
        if !existing.iter().any(|item| item.nic.mac == profile.nic.mac) {
            return Ok(profile);
        }
    }
    Err(ApiError::internal(
        "could not draw an unused network address for the account",
    ))
}

/// Keeps an existing profile consistent with a changed VM memory allocation.
pub(crate) fn fit_memory(profile: &mut HardwareProfile, memory_mib: u32) -> Result<(), ApiError> {
    let mut seed = [0u8; 32];
    getrandom::fill(&mut seed)
        .map_err(|error| internal("no randomness for a hardware profile", &error))?;
    profile.fit_memory(memory_mib, seed);
    profile.validate().map_err(api)
}

/// This Mac's own hardware, read once. `None` on a PC, or when the system does not say.
fn host_identity() -> Option<&'static HostIdentity> {
    static HOST: OnceLock<Option<HostIdentity>> = OnceLock::new();
    HOST.get_or_init(|| {
        #[cfg(target_os = "macos")]
        {
            cm_platform::host_hardware()
                .ok()
                .flatten()
                .map(|host| HostIdentity {
                    model_name: host.model_name,
                    model_id: host.model_id,
                    chip: host.chip,
                    firmware: host.firmware,
                })
        }
        #[cfg(not(target_os = "macos"))]
        {
            None
        }
    })
    .as_ref()
}

/// The draw itself, with its seed given: a collision only moves on to the next seed.
fn generate_avoiding(
    base: [u8; 32],
    taken_presets: &[String],
    taken_macs: &[String],
    memory_mib: u32,
) -> Result<HardwareProfile, ApiError> {
    for attempt in 0..ATTEMPTS {
        let mut seed = base;
        seed[0] ^= attempt;
        let mut profile =
            HardwareProfile::generate_for(HardwareArch::host(), seed, taken_presets, memory_mib)
                .map_err(api)?;
        // Profiles recovered from old formats retain their original host-matching behavior.
        if profile.arch == HardwareArch::Aarch64
            && let Some(host) = host_identity()
        {
            profile.adopt_host(host).map_err(api)?;
        }
        if !taken_macs.iter().any(|mac| mac == &profile.nic.mac) {
            return Ok(profile);
        }
    }
    Err(ApiError::internal(
        "could not draw an unused network address for the account",
    ))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn an_address_another_account_uses_is_never_handed_out_again() {
        let first = generate_avoiding([0x21; 32], &[], &[], 4096).unwrap();
        let second =
            generate_avoiding([0x21; 32], &[], std::slice::from_ref(&first.nic.mac), 4096).unwrap();
        assert_ne!(second.nic.mac, first.nic.mac);
        // The retry draws a new seed, so it may also land on another machine; what must not
        // happen is handing out the address another account already uses.
        assert!(!second.nic.mac.is_empty());
    }

    #[test]
    fn a_whole_catalog_of_machines_is_avoided_when_another_one_is_free() {
        let presets: Vec<String> = cm_model::preset_summaries(HardwareArch::host())
            .unwrap()
            .into_iter()
            .map(|preset| preset.id)
            .collect();
        let profile =
            generate_avoiding([0x31; 32], &presets[..presets.len() - 1], &[], 4096).unwrap();
        assert_eq!(profile.preset, presets[presets.len() - 1]);
    }
}
