//! Values of the interfaces written by hand (the host services and the plugin's exports) to JSON
//! and back, by the plugin's own types alone: arguments and record fields by their
//! WIT names in lower camel case, `list<u8>` as standard base64, tuples as arrays, enum cases by
//! name.

use cm_plugin_channel::host::{decode_bytes, encode_bytes};
use serde_json::{Map, Value};
use wasmtime::component::{Type, Val};

use super::Mismatch;

type Result<T> = std::result::Result<T, Mismatch>;

fn shape(what: impl std::fmt::Display) -> Mismatch {
    Mismatch::Shape(what.to_string())
}

/// `read-file` → `readFile`.
pub(crate) fn camel(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut upper = false;
    for character in name.chars() {
        if character == '-' {
            upper = true;
        } else if upper {
            out.extend(character.to_uppercase());
            upper = false;
        } else {
            out.push(character);
        }
    }
    out
}

/// Arguments by name, as a call's `params` (`null` when there are none).
pub(crate) fn arguments<'a>(
    named: impl IntoIterator<Item = (&'a str, &'a Val, Type)>,
) -> Result<Value> {
    let mut object = Map::new();
    for (name, val, ty) in named {
        object.insert(camel(name), to_json(val, &ty)?);
    }
    Ok(if object.is_empty() {
        Value::Null
    } else {
        Value::Object(object)
    })
}

pub(crate) fn to_json(val: &Val, ty: &Type) -> Result<Value> {
    Ok(match (val, ty) {
        (Val::Bool(value), _) => Value::from(*value),
        (Val::U8(value), _) => Value::from(*value),
        (Val::U16(value), _) => Value::from(*value),
        (Val::U32(value), _) => Value::from(*value),
        (Val::U64(value), _) => Value::from(*value),
        (Val::S8(value), _) => Value::from(*value),
        (Val::S16(value), _) => Value::from(*value),
        (Val::S32(value), _) => Value::from(*value),
        (Val::S64(value), _) => Value::from(*value),
        (Val::Float32(value), _) if value.is_finite() => Value::from(*value),
        (Val::Float64(value), _) if value.is_finite() => Value::from(*value),
        (Val::Char(value), _) => Value::from(value.to_string()),
        (Val::String(value), _) => Value::from(value.as_str()),
        (Val::List(items), Type::List(list)) if matches!(list.ty(), Type::U8) => {
            let bytes = items
                .iter()
                .map(|item| match item {
                    Val::U8(byte) => Ok(*byte),
                    _ => Err(shape("a list of bytes has something else")),
                })
                .collect::<Result<Vec<u8>>>()?;
            Value::from(encode_bytes(&bytes))
        }
        (Val::List(items), Type::List(list)) => {
            let item = list.ty();
            Value::Array(
                items
                    .iter()
                    .map(|val| to_json(val, &item))
                    .collect::<Result<_>>()?,
            )
        }
        (Val::Tuple(items), Type::Tuple(tuple)) => Value::Array(
            items
                .iter()
                .zip(tuple.types())
                .map(|(val, ty)| to_json(val, &ty))
                .collect::<Result<_>>()?,
        ),
        (Val::Record(fields), Type::Record(record)) => {
            let mut object = Map::new();
            for ((name, val), field) in fields.iter().zip(record.fields()) {
                object.insert(camel(name), to_json(val, &field.ty)?);
            }
            Value::Object(object)
        }
        (Val::Option(None), _) => Value::Null,
        (Val::Option(Some(val)), Type::Option(option)) => to_json(val, &option.ty())?,
        (Val::Enum(case), _) => Value::from(case.as_str()),
        (Val::Flags(names), _) => Value::from(names.clone()),
        _ => return Err(shape(format!("{val:?} cannot be sent"))),
    })
}

pub(crate) fn to_val(json: &Value, ty: &Type) -> Result<Val> {
    let unfit = || shape(format!("{json} does not fit the plugin's {}", kind(ty)));
    let unsigned = || json.as_u64().ok_or_else(unfit);
    let signed = || json.as_i64().ok_or_else(unfit);
    Ok(match ty {
        Type::Bool => Val::Bool(json.as_bool().ok_or_else(unfit)?),
        Type::U8 => Val::U8(unsigned()?.try_into().map_err(|_| unfit())?),
        Type::U16 => Val::U16(unsigned()?.try_into().map_err(|_| unfit())?),
        Type::U32 => Val::U32(unsigned()?.try_into().map_err(|_| unfit())?),
        Type::U64 => Val::U64(unsigned()?),
        Type::S8 => Val::S8(signed()?.try_into().map_err(|_| unfit())?),
        Type::S16 => Val::S16(signed()?.try_into().map_err(|_| unfit())?),
        Type::S32 => Val::S32(signed()?.try_into().map_err(|_| unfit())?),
        Type::S64 => Val::S64(signed()?),
        Type::Float32 => Val::Float32(json.as_f64().ok_or_else(unfit)? as f32),
        Type::Float64 => Val::Float64(json.as_f64().ok_or_else(unfit)?),
        Type::String => Val::String(json.as_str().ok_or_else(unfit)?.to_owned()),
        Type::Char => {
            let mut characters = json.as_str().ok_or_else(unfit)?.chars();
            match (characters.next(), characters.next()) {
                (Some(character), None) => Val::Char(character),
                _ => return Err(unfit()),
            }
        }
        Type::List(list) if matches!(list.ty(), Type::U8) => {
            let bytes = decode_bytes(json.as_str().ok_or_else(unfit)?).map_err(|_| unfit())?;
            Val::List(bytes.into_iter().map(Val::U8).collect())
        }
        Type::List(list) => {
            let item = list.ty();
            let items = json.as_array().ok_or_else(unfit)?;
            Val::List(
                items
                    .iter()
                    .map(|json| to_val(json, &item))
                    .collect::<Result<_>>()?,
            )
        }
        Type::Tuple(tuple) => {
            let items = json.as_array().ok_or_else(unfit)?;
            if items.len() != tuple.types().len() {
                return Err(unfit());
            }
            Val::Tuple(
                items
                    .iter()
                    .zip(tuple.types())
                    .map(|(json, ty)| to_val(json, &ty))
                    .collect::<Result<_>>()?,
            )
        }
        Type::Record(record) => {
            if !json.is_object() {
                return Err(unfit());
            }
            let mut fields = Vec::new();
            for field in record.fields() {
                let value = json.get(camel(field.name)).unwrap_or(&Value::Null);
                if value.is_null() && !matches!(field.ty, Type::Option(_)) {
                    return Err(Mismatch::Unknown(format!(
                        "this version of the app does not give {}",
                        camel(field.name)
                    )));
                }
                fields.push((field.name.to_owned(), to_val(value, &field.ty)?));
            }
            Val::Record(fields)
        }
        Type::Option(_) if json.is_null() => Val::Option(None),
        Type::Option(option) => Val::Option(Some(Box::new(to_val(json, &option.ty())?))),
        Type::Enum(cases) => {
            let case = json.as_str().ok_or_else(unfit)?;
            match [case, "unknown"]
                .into_iter()
                .find(|case| cases.names().any(|own| own == *case))
            {
                Some(case) => Val::Enum(case.to_owned()),
                None => {
                    return Err(Mismatch::Unknown(format!(
                        "this plugin does not know {case}"
                    )));
                }
            }
        }
        _ => return Err(unfit()),
    })
}

fn kind(ty: &Type) -> &'static str {
    match ty {
        Type::Bool => "bool",
        Type::String | Type::Char => "text",
        Type::List(_) => "list",
        Type::Record(_) => "record",
        Type::Tuple(_) => "tuple",
        Type::Option(_) => "option",
        Type::Enum(_) => "enum",
        Type::Variant(_) => "variant",
        Type::Result(_) => "result",
        _ => "number or other type",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_become_lower_camel_case() {
        assert_eq!(camel("read-file"), "readFile");
        assert_eq!(camel("retry-after-ms"), "retryAfterMs");
        assert_eq!(camel("page"), "page");
    }
}
