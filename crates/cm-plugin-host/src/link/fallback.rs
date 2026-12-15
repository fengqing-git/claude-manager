//! Functions of the plugin API this app does not have, or has in a shape this plugin does not:
//! they answer `unavailable`, in whatever form the function's result allows.

use cm_plugin_channel::ApiError;
use wasmtime::bail;
use wasmtime::component::types::ComponentFunc;
use wasmtime::component::{LinkerInstance, Type, Val};

use super::errors::error_val;
use crate::state::State;

pub(super) fn define(
    instance: &mut LinkerInstance<'_, State>,
    interface: &str,
    function: &str,
    ty: &ComponentFunc,
) -> wasmtime::Result<()> {
    let message = format!("{interface}.{function} is not in this version of the app");
    if ty.async_() {
        instance.func_new_concurrent(function, move |_, ty, _, results| {
            let answered = answer(&ty, &message, results);
            Box::pin(async move { answered })
        })
    } else {
        instance.func_new(function, move |_, ty, _, results| {
            answer(&ty, &message, results)
        })
    }
}

fn answer(ty: &ComponentFunc, message: &str, results: &mut [Val]) -> wasmtime::Result<()> {
    let (Some(result), Some(slot)) = (ty.results().next(), results.first_mut()) else {
        return Ok(());
    };
    *slot = match result {
        Type::Result(result) => Val::Result(Err(result
            .err()
            .map(|ty| error_val(&ApiError::unavailable(message), &ty).map(Box::new))
            .transpose()?)),
        Type::Option(_) => Val::Option(None),
        _ => bail!("{message}"),
    };
    Ok(())
}
