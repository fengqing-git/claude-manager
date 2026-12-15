//! Errors in the plugin's own error type: the `api-error` record of the plugin API, field by
//! field, whatever version of it the plugin has.

use cm_plugin_channel::{ApiError, ErrorCode};
use wasmtime::bail;
use wasmtime::component::types::{ComponentFunc, Enum};
use wasmtime::component::{Type, Val};

use crate::convert::Mismatch;

/// `error` as a value of `ty`.
pub(super) fn error_val(error: &ApiError, ty: &Type) -> wasmtime::Result<Val> {
    Ok(match ty {
        Type::Record(record) => {
            let mut fields = Vec::new();
            for field in record.fields() {
                let val = match (field.name, &field.ty) {
                    ("code", Type::Enum(cases)) => Val::Enum(code(cases, error.code)),
                    ("message", _) => Val::String(error.message.clone()),
                    ("app-code", _) => text(error.app_code.as_deref()),
                    ("params", _) => Val::List(
                        error
                            .params
                            .iter()
                            .map(|(key, value)| {
                                Val::Tuple(vec![
                                    Val::String(key.clone()),
                                    Val::String(value.clone()),
                                ])
                            })
                            .collect(),
                    ),
                    ("retry-after-ms", _) => {
                        Val::Option(error.retry_after_ms.map(|ms| Box::new(Val::U64(ms))))
                    }
                    (_, Type::Option(_)) => Val::Option(None),
                    (name, _) => bail!("this app does not know the error field {name}"),
                };
                fields.push((field.name.to_owned(), val));
            }
            Val::Record(fields)
        }
        Type::Enum(cases) => Val::Enum(code(cases, error.code)),
        Type::String => Val::String(error.to_string()),
        _ => bail!("the plugin's error type cannot say what went wrong: {error}"),
    })
}

fn code(cases: &Enum, code: ErrorCode) -> String {
    let has = |name: &str| cases.names().any(|case| case == name);
    if has(code.as_str()) {
        code.as_str().to_owned()
    } else {
        ErrorCode::Internal.as_str().to_owned()
    }
}

fn text(value: Option<&str>) -> Val {
    Val::Option(value.map(|value| Box::new(Val::String(value.to_owned()))))
}

/// The result `answer` gives a function returning `result<T, E>`, with `ok` turning the daemon's
/// JSON into the plugin's `T`.
pub(super) fn result_val(
    func: &ComponentFunc,
    answer: Result<serde_json::Value, ApiError>,
    ok: impl FnOnce(&serde_json::Value, &Type) -> Result<Val, Mismatch>,
) -> wasmtime::Result<Val> {
    let Some(Type::Result(result)) = func.results().next() else {
        bail!("the plugin expects no result where the app gives one");
    };
    let error = |error: &ApiError| -> wasmtime::Result<Option<Box<Val>>> {
        result
            .err()
            .map(|ty| error_val(error, &ty).map(Box::new))
            .transpose()
    };
    Ok(Val::Result(match answer {
        Ok(json) => match result.ok() {
            None => Ok(None),
            Some(ty) => match ok(&json, &ty) {
                Ok(val) => Ok(Some(Box::new(val))),
                Err(mismatch) => Err(error(&ApiError::internal(format!(
                    "this plugin cannot take the app's answer: {mismatch}"
                )))?),
            },
        },
        Err(failure) => Err(error(&failure)?),
    }))
}

/// A refusal before the daemon is asked: what the plugin passed does not convert.
pub(super) fn refused(mismatch: &Mismatch) -> ApiError {
    ApiError::invalid(mismatch.to_string())
}
