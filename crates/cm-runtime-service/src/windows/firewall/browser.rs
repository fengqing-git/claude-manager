//! The persistent rules releases up to 0.1.62 installed to cut their account browser's direct
//! connections. Removing the runtime service still removes them.

use std::io;

use windows_sys::core::GUID;

use super::owned::Owner;

const OWNER: Owner = Owner {
    provider: GUID::from_u128(0x7a1f0c52_3b64_4e8d_9c21_5d0e8f6ab347),
    sublayer: GUID::from_u128(0x2e94c7d1_86a0_4b3f_a15c_c83d07f2e916),
    name: "Claude Manager account browser",
};

pub(super) fn remove_owned() -> io::Result<()> {
    super::remove_provider(OWNER.provider, OWNER.sublayer)
}
