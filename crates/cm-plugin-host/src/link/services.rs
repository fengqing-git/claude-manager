//! The host services (`http`, `storage`, `notify`, `ui`), by their public names, with
//! arguments by name and results converted by the plugin's own types.

use cm_plugin_channel::host::SERVICES;
use wasmtime::component::LinkerInstance;

use super::Host;
use super::errors::{refused, result_val};
use crate::convert::plain;
use crate::state::State;

/// `storage`, `read-file` → `storage.readFile`.
pub(super) fn public_name(interface: &str, function: &str) -> String {
    format!("{interface}.{}", plain::camel(function))
}

pub(super) fn has(interface: &str, function: &str) -> bool {
    SERVICES.contains(&public_name(interface, function).as_str())
}

pub(super) fn define(
    instance: &mut LinkerInstance<'_, State>,
    host: &Host,
    interface: &str,
    function: &str,
) -> wasmtime::Result<()> {
    let api = public_name(interface, function);
    let host = host.clone();
    instance.func_new_concurrent(function, move |_, ty, params, results| {
        let (host, api) = (host.clone(), api.clone());
        Box::pin(async move {
            let named = ty
                .params()
                .zip(params)
                .map(|((name, ty), val)| (name, val, ty));
            let answer = match plain::arguments(named) {
                Ok(json) => host.call(&api, json).await,
                Err(mismatch) => Err(refused(&mismatch)),
            };
            results[0] = result_val(&ty, answer, plain::to_val)?;
            Ok(())
        })
    })
}
