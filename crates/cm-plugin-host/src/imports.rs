//! What a plugin may import and must export. Everything of the plugin API is answered, also what
//! this version of the app does not have; of WASI only what gives no reach into the computer:
//! the command-line world without arguments or environment, clocks, random numbers, and a
//! filesystem without a single directory (QuickJS imports one whether it is used or not).
//! Anything else, such as sockets or HTTP, keeps the plugin from being installed.

use thiserror::Error;
use wasmtime::Engine;
use wasmtime::component::Component;
use wasmtime::component::types::ComponentItem;

use crate::api;

/// Interfaces of these WASI packages, by package and the versions that are linked.
const WASI: &[(&str, &[&str])] = &[
    ("cli", &["0.2.", "0.3."]),
    ("clocks", &["0.2.", "0.3."]),
    ("random", &["0.2.", "0.3."]),
    ("io", &["0.2."]),
    ("filesystem", &["0.2.", "0.3."]),
];

#[derive(Debug, Error, PartialEq, Eq)]
pub(crate) enum Refused {
    #[error("the plugin imports what plugins cannot have: {}", .0.join(", "))]
    Imports(Vec<String>),
    #[error("the plugin does not export claude-manager:plugin/lifecycle")]
    NoLifecycle,
}

pub(crate) fn check(engine: &Engine, component: &Component) -> Result<(), Refused> {
    let ty = component.component_type();
    let refused: Vec<String> = ty
        .imports(engine)
        .filter(|(name, item)| {
            !(matches!(item.ty, ComponentItem::ComponentInstance(_)) && allowed(name))
        })
        .map(|(name, _)| name.to_owned())
        .collect();
    if !refused.is_empty() {
        return Err(Refused::Imports(refused));
    }
    let lifecycle = ty.exports(engine).any(|(name, item)| {
        api::plugin_interface(name) == Some("lifecycle")
            && matches!(item.ty, ComponentItem::ComponentInstance(_))
    });
    if !lifecycle {
        return Err(Refused::NoLifecycle);
    }
    Ok(())
}

fn allowed(import: &str) -> bool {
    if api::plugin_interface(import).is_some() {
        return true;
    }
    let Some((path, version)) = import.split_once('@') else {
        return false;
    };
    let Some((package, _interface)) = path.strip_prefix("wasi:").and_then(|p| p.split_once('/'))
    else {
        return false;
    };
    WASI.iter().any(|(name, versions)| {
        *name == package && versions.iter().any(|prefix| version.starts_with(prefix))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_plugin_api_and_harmless_wasi_are_allowed() {
        for import in [
            "claude-manager:plugin/accounts@1.0.0",
            "claude-manager:plugin/something-newer@1.3.0",
            "wasi:cli/environment@0.3.0",
            "wasi:cli/stdout@0.2.12",
            "wasi:clocks/monotonic-clock@0.2.12",
            "wasi:random/insecure-seed@0.2.0",
            "wasi:io/streams@0.2.12",
            "wasi:filesystem/preopens@0.2.12",
        ] {
            assert!(allowed(import), "{import}");
        }
    }

    #[test]
    fn the_network_and_strangers_are_not() {
        for import in [
            "wasi:sockets/tcp@0.2.12",
            "wasi:sockets/tcp@0.3.0",
            "wasi:http/outgoing-handler@0.2.0",
            "wasi:io/streams@0.3.0",
            "wasi:cli/environment@0.4.0",
            "wasi:cli",
            "claude-manager:plugin/accounts@2.0.0",
            "evil:plugin/backdoor@1.0.0",
        ] {
            assert!(!allowed(import), "{import}");
        }
    }
}
