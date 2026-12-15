//! The one Wasmtime configuration of the plugin host: `precompile` and `run` must agree on it, or
//! Wasmtime refuses the compiled code.

use std::hash::{Hash, Hasher};

use sha2::{Digest, Sha256};
use wasmtime::{Config, Engine, OptLevel, Strategy, WasmBacktraceDetails};

/// The guest's own stack; deep recursion traps instead of growing it.
const WASM_STACK: usize = 1 << 20;

pub(crate) fn new() -> wasmtime::Result<Engine> {
    let mut config = Config::new();
    // Cranelift, not Winch: Winch has no epoch interruption.
    config.strategy(Strategy::Cranelift);
    config.cranelift_opt_level(OptLevel::Speed);
    config.wasm_component_model(true);
    config.wasm_component_model_async(true);
    config.epoch_interruption(true);
    config.max_wasm_stack(WASM_STACK);
    config.async_stack_size(WASM_STACK * 2);
    config.debug_info(false);
    config.wasm_backtrace_details(WasmBacktraceDetails::Disable);
    crate::code::configure(&mut config);
    Engine::new(&config)
}

/// What compiled code depends on: Wasmtime's version, the target and every setting above.
pub(crate) fn fingerprint(engine: &Engine) -> String {
    let mut hasher = DigestHasher(Sha256::new());
    engine.precompile_compatibility_hash().hash(&mut hasher);
    hex(&hasher.0.finalize())
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

struct DigestHasher(Sha256);

impl Hasher for DigestHasher {
    fn write(&mut self, bytes: &[u8]) {
        self.0.update(bytes);
    }

    fn finish(&self) -> u64 {
        let digest = self.0.clone().finalize();
        u64::from_le_bytes(digest[..8].try_into().unwrap_or_default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fingerprint_is_stable_within_a_build() {
        let (first, second) = (new().unwrap(), new().unwrap());
        assert_eq!(fingerprint(&first), fingerprint(&second));
        assert_eq!(fingerprint(&first).len(), 64);
    }
}
