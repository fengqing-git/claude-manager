//! The methods of api.json, answered from the scenario: what the plugin passes becomes the app's
//! JSON, and the answer becomes the plugin's own types, as in the app's plugin host.

use std::sync::Arc;

use serde_json::Value;
use wasmtime::component::types::ComponentItem;
use wasmtime::component::{Component, Linker, Val};
use wasmtime::error::Context as _;
use wasmtime::{Engine, Result, bail};

use crate::convert::Api;
use crate::host::{Failure, State};

/// A QuickJS component imports every function of its world, used or not, and a plugin built
/// against a later API may import what this host has never heard of: such calls answer
/// `unavailable`, as in the app.
pub fn link_unavailable(
    linker: &mut Linker<State>,
    engine: &Engine,
    component: &Component,
) -> Result<()> {
    for (name, item) in component.component_type().imports(engine) {
        let ComponentItem::ComponentInstance(own) = item.ty else {
            continue;
        };
        if !name.starts_with("claude-manager:plugin/") {
            continue;
        }
        let mut instance = linker.instance(name)?;
        for (name, item) in own.exports(engine) {
            let ComponentItem::ComponentFunc(function) = item.ty else {
                continue;
            };
            if function.async_() {
                instance.func_new_concurrent(name, |_, _, _, results| {
                    results[0] = Val::Result(Err(Some(Box::new(
                        Failure::new("unavailable", "not in this version of the app").to_val(),
                    ))));
                    Box::pin(async { Ok(()) })
                })?;
            } else {
                instance.func_new(name, |_, _, _, _| bail!("not in this version of the app"))?;
            }
        }
    }
    Ok(())
}

pub fn link(linker: &mut Linker<State>, api: &Arc<Api>) -> Result<()> {
    for interface in api.interfaces()? {
        let name = interface["name"]
            .as_str()
            .context("an interface has a name")?;
        let mut instance = linker.instance(&format!("claude-manager:plugin/{name}@1.0.0"))?;
        for function in interface["functions"].as_array().context("functions")? {
            let wit = function["wit"]
                .as_str()
                .context("a function has a WIT name")?;
            let (api, function) = (api.clone(), Arc::new(function.clone()));
            instance.func_new_concurrent(wit, move |accessor, ty, params, results| {
                let (api, function) = (api.clone(), function.clone());
                Box::pin(async move {
                    let name = function["api"].as_str().unwrap_or_default();
                    let json = match params {
                        [] => Value::Null,
                        [val] => api.to_json(&function["params"], val)?,
                        _ => bail!("{name} takes one record"),
                    };
                    let answer =
                        accessor.with(|mut access| access.get().answer(&function, &json))?;
                    tokio::task::yield_now().await;
                    let ok = ty
                        .results()
                        .next()
                        .context("a result")?
                        .unwrap_result()
                        .ok();
                    results[0] = Val::Result(match answer {
                        Ok(json) => Ok(match ok {
                            Some(ty) => {
                                let val = api.to_val(&function["result"], &json, &ty);
                                Some(Box::new(val.with_context(|| format!("{name}'s answer"))?))
                            }
                            None => None,
                        }),
                        Err(failure) => Err(Some(Box::new(failure.to_val()))),
                    });
                    Ok(())
                })
            })?;
        }
    }
    Ok(())
}
