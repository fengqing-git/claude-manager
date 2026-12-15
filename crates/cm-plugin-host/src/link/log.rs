//! `log.write`: a log frame.

use std::sync::Arc;

use cm_plugin_channel::LogLevel;
use wasmtime::component::types::ComponentFunc;
use wasmtime::component::{LinkerInstance, Type, Val};

use super::Host;
use crate::state::State;

pub(super) fn fits(ty: &ComponentFunc) -> bool {
    matches!(
        ty.params().map(|(_, ty)| ty).collect::<Vec<_>>().as_slice(),
        [Type::Enum(_), Type::String]
    ) && ty.results().next().is_none()
}

pub(super) fn write(instance: &mut LinkerInstance<'_, State>, host: &Host) -> wasmtime::Result<()> {
    let channel = Arc::clone(&host.channel);
    instance.func_new("write", move |_, _, params, _| {
        if let [Val::Enum(level), Val::String(message)] = params {
            channel.log(level_of(level), message);
        }
        Ok(())
    })
}

fn level_of(name: &str) -> LogLevel {
    match name {
        "debug" => LogLevel::Debug,
        "warn" => LogLevel::Warn,
        "error" => LogLevel::Error,
        _ => LogLevel::Info,
    }
}
