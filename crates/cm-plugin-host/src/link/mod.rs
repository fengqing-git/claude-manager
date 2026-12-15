//! The host's side of every import of the plugin. Each function the plugin imports from the plugin
//! API gets an answer: the daemon's, the host's own, or `unavailable` for what this version of the
//! app does not have. Types are taken from the plugin as it was built, and values are converted
//! name by name, so plugins built against older or newer API versions run too.

mod clock;
mod errors;
mod events;
mod fallback;
mod log;
mod methods;
mod output;
mod services;
mod typed;
mod wasi;

use std::sync::Arc;

use cm_plugin_channel::{ApiError, LogLevel};
use serde_json::Value;
use wasmtime::Engine;
use wasmtime::component::types::{ComponentFunc, ComponentItem};
use wasmtime::component::{Component, InstancePre, Linker, LinkerInstance};

pub(crate) use output::LogStream;

use crate::api::{self, Api};
use crate::busy::Busy;
use crate::channel::Channel;
use crate::state::State;

/// What the host functions share.
#[derive(Debug, Clone)]
pub(crate) struct Host {
    pub(crate) channel: Arc<Channel>,
    pub(crate) api: Arc<Api>,
    pub(crate) busy: Arc<Busy>,
}

impl Host {
    /// Calls the daemon. The plugin waits meanwhile, which ends its busy stretch.
    async fn call(&self, api: &str, params: Value) -> Result<Value, ApiError> {
        let answer = self.channel.call(api, params).await;
        self.busy.waited();
        answer
    }
}

/// The plugin's imports, resolved: with byte lists passed whole where the plugin's types allow
/// it, otherwise everything converted value by value.
pub(crate) fn prepare(
    engine: &Engine,
    component: &Component,
    host: &Host,
) -> wasmtime::Result<InstancePre<State>> {
    if let Ok(pre) = linker(engine, component, host, true)?.instantiate_pre(component) {
        return Ok(pre);
    }
    let pre = linker(engine, component, host, false)?.instantiate_pre(component)?;
    host.channel.log(LogLevel::Info, SLOW_BYTES);
    Ok(pre)
}

/// Told when the typed forms do not fit the plugin, as when it was built against other versions
/// of the `http` or `storage` interfaces.
const SLOW_BYTES: &str = "this plugin's http and storage types differ from this app's: their bytes are converted one by one, which is slower";

fn linker(
    engine: &Engine,
    component: &Component,
    host: &Host,
    typed: bool,
) -> wasmtime::Result<Linker<State>> {
    let mut linker = Linker::new(engine);
    wasi::add(&mut linker)?;
    for (name, item) in component.component_type().imports(engine) {
        let Some(interface) = api::plugin_interface(name) else {
            continue;
        };
        let ComponentItem::ComponentInstance(imported) = item.ty else {
            continue;
        };
        let mut instance = linker.instance(name)?;
        for (function, item) in imported.exports(engine) {
            if let ComponentItem::ComponentFunc(ty) = item.ty {
                define(&mut instance, host, interface, function, &ty, typed)?;
            }
        }
    }
    Ok(linker)
}

fn define(
    instance: &mut LinkerInstance<'_, State>,
    host: &Host,
    interface: &str,
    function: &str,
    ty: &ComponentFunc,
    typed: bool,
) -> wasmtime::Result<()> {
    match (interface, function) {
        ("clock", "now") if clock::now_fits(ty) => clock::now(instance),
        ("clock", "sleep") if clock::sleep_fits(ty) => clock::sleep(instance, host),
        ("log", "write") if log::fits(ty) => log::write(instance, host),
        ("events", "subscribe") if events::fits(ty) => events::subscribe(instance, host),
        _ if typed && typed::has(interface, function) => {
            typed::define(instance, host, interface, function)
        }
        _ if services::has(interface, function) && ty.async_() => {
            services::define(instance, host, interface, function)
        }
        _ if host.api.method(interface, function).is_some() && ty.async_() => {
            methods::define(instance, host, interface, function)
        }
        _ => fallback::define(instance, interface, function, ty),
    }
}

/// Whether every import of the plugin can be answered, for `precompile`.
pub(crate) fn check(engine: &Engine, component: &Component) -> wasmtime::Result<()> {
    let (channel, _outgoing) = Channel::new();
    let host = Host {
        channel: Arc::new(channel),
        api: Arc::new(Api::embedded()?),
        busy: Arc::default(),
    };
    prepare(engine, component, &host).map(drop)
}

#[cfg(test)]
mod tests;
