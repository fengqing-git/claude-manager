//! Compiled components in executable memory.
//!
//! macOS's hardened runtime lets this program run code it made only from memory mapped with
//! `MAP_JIT`, which the `allow-jit` entitlement permits; Wasmtime's own loader maps ordinary
//! memory and makes it executable, which the system answers by killing the process. So on macOS
//! the compiled component is copied into a `MAP_JIT` region and Wasmtime runs it from there.
#![allow(unsafe_code)]

#[cfg(target_os = "macos")]
mod jit;

use wasmtime::component::Component;
use wasmtime::{Config, Engine};

pub(crate) fn configure(config: &mut Config) {
    #[cfg(target_os = "macos")]
    config.with_custom_code_memory(Some(std::sync::Arc::new(jit::Published)));
    #[cfg(not(target_os = "macos"))]
    let _ = config;
}

/// Loads what `Engine::precompile_component` made with this engine's configuration.
///
/// The bytes become native code: callers pass only what `cache::open` accepted or what this
/// process just compiled.
pub(crate) fn load(engine: &Engine, compiled: &[u8]) -> wasmtime::Result<Component> {
    #[cfg(target_os = "macos")]
    {
        let region = jit::copy(compiled)?;
        // SAFETY: the region holds bytes from `precompile_component` of an engine configured
        // like this one, and is never written again or unmapped (`jit::copy`).
        unsafe { Component::deserialize_raw(engine, region) }
    }
    #[cfg(not(target_os = "macos"))]
    {
        // SAFETY: the bytes come from `precompile_component` of an engine configured like this
        // one; Wasmtime checks the configuration again itself.
        unsafe { Component::deserialize(engine, compiled) }
    }
}
