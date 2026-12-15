//! The daemon's methods (`api.json`): a call by public name, with `params` and the result
//! converted by the types in `api.json` and the plugin's own.

use std::sync::Arc;

use serde_json::Value;
use wasmtime::component::{LinkerInstance, Val};

use super::Host;
use super::errors::{refused, result_val};
use crate::api::Api;
use crate::convert::{self, Mismatch};
use crate::state::State;

#[derive(Debug)]
struct Method {
    api: String,
    params: Value,
    result: Value,
}

pub(super) fn define(
    instance: &mut LinkerInstance<'_, State>,
    host: &Host,
    interface: &str,
    function: &str,
) -> wasmtime::Result<()> {
    let Some(found) = host.api.method(interface, function) else {
        wasmtime::bail!("{interface}.{function} is no method");
    };
    let method = Arc::new(Method {
        api: found.api.clone(),
        params: found.params.clone(),
        result: found.result.clone(),
    });
    let host = host.clone();
    instance.func_new_concurrent(function, move |_, ty, params, results| {
        let (host, method) = (host.clone(), Arc::clone(&method));
        Box::pin(async move {
            let answer = match params_json(&host.api, &method.params, params) {
                Ok(json) => host.call(&method.api, json).await,
                Err(mismatch) => Err(refused(&mismatch)),
            };
            let api = &host.api;
            results[0] = result_val(&ty, answer, |json, own| {
                if method.result.is_null() {
                    return Err(Mismatch::Unknown(
                        "the app's answer has nothing in it".into(),
                    ));
                }
                convert::to_val(api, &method.result, json, own)
            })?;
            Ok(())
        })
    })
}

fn params_json(api: &Api, ty: &Value, params: &[Val]) -> Result<Value, Mismatch> {
    match params {
        [] if ty.is_null() => Ok(Value::Null),
        [val] if !ty.is_null() => convert::to_json(api, ty, val),
        _ => Err(Mismatch::Unknown(
            "the plugin passes other parameters than this version of the app takes".into(),
        )),
    }
}
