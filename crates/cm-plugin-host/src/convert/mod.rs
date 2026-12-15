//! WIT values to the daemon's JSON and back, for the generated interfaces: by `api.json` and by
//! the plugin's own types, name by name, never by position. The plugin was compiled against the
//! WIT of its day, which may be older or newer than this app's (api/README.md).

pub(crate) mod plain;

use serde_json::{Map, Value};
use thiserror::Error;
use wasmtime::component::{Type, Val};

use crate::api::Api;

#[derive(Debug, Error, PartialEq, Eq)]
pub(crate) enum Mismatch {
    /// A name one side has and the other does not: a plugin built for another version.
    #[error("{0}")]
    Unknown(String),
    /// A value that does not fit its type.
    #[error("{0}")]
    Shape(String),
}

type Result<T> = std::result::Result<T, Mismatch>;

fn shape(what: impl std::fmt::Display) -> Mismatch {
    Mismatch::Shape(what.to_string())
}

/// What the plugin passed, as the daemon reads it.
pub(crate) fn to_json(api: &Api, ty: &Value, val: &Val) -> Result<Value> {
    if let Some(name) = ty.as_str() {
        return primitive_to_json(name, val);
    }
    let (kind, inner) = only(ty)?;
    Ok(match (kind, val) {
        ("option", Val::Option(None)) => Value::Null,
        ("option", Val::Option(Some(val))) => to_json(api, inner, val)?,
        ("list", Val::List(items)) => Value::Array(
            items
                .iter()
                .map(|val| to_json(api, inner, val))
                .collect::<Result<_>>()?,
        ),
        ("map", Val::List(pairs)) => {
            let mut object = Map::new();
            for pair in pairs {
                let Val::Tuple(pair) = pair else {
                    return Err(shape("a map entry is no pair"));
                };
                let [Val::String(key), val] = pair.as_slice() else {
                    return Err(shape("a map entry is no pair"));
                };
                object.insert(key.clone(), to_json(api, inner, val)?);
            }
            Value::Object(object)
        }
        ("ref", val) => defined_to_json(api, text(inner)?, val)?,
        _ => return Err(shape(format!("a value does not fit {ty}"))),
    })
}

fn primitive_to_json(name: &str, val: &Val) -> Result<Value> {
    Ok(match (name, val) {
        ("json", Val::String(text)) => {
            serde_json::from_str(text).map_err(|_| shape("a json value is no JSON text"))?
        }
        ("string", Val::String(text)) => Value::from(text.as_str()),
        ("bool", Val::Bool(value)) => Value::from(*value),
        ("u8", Val::U8(value)) => Value::from(*value),
        ("u16", Val::U16(value)) => Value::from(*value),
        ("u32", Val::U32(value)) => Value::from(*value),
        ("u64", Val::U64(value)) => Value::from(*value),
        ("s8", Val::S8(value)) => Value::from(*value),
        ("s16", Val::S16(value)) => Value::from(*value),
        ("s32", Val::S32(value)) => Value::from(*value),
        ("s64", Val::S64(value)) => Value::from(*value),
        ("f32", Val::Float32(value)) if value.is_finite() => Value::from(*value),
        ("f64", Val::Float64(value)) if value.is_finite() => Value::from(*value),
        _ => return Err(shape(format!("a value is no {name}"))),
    })
}

fn defined_to_json(api: &Api, name: &str, val: &Val) -> Result<Value> {
    let definition = definition(api, name)?;
    if let Some(alias) = definition.get("alias") {
        return to_json(api, alias, val);
    }
    match val {
        Val::Record(fields) => {
            let mut object = Map::new();
            for (field_name, val) in fields {
                let Some(field) = find(&definition["record"], "name", field_name) else {
                    // A field of a newer API, which this app would not read anyway.
                    if matches!(val, Val::Option(None)) {
                        continue;
                    }
                    return Err(Mismatch::Unknown(format!(
                        "this version of the app does not know {name}.{field_name}"
                    )));
                };
                let json = to_json(api, &field["type"], val)?;
                if !(json.is_null() && field.get("optional").is_some()) {
                    object.insert(text(&field["wire"])?.to_owned(), json);
                }
            }
            Ok(Value::Object(object))
        }
        Val::Enum(case) => wire_of(&definition["enum"], name, case),
        Val::Variant(case_name, payload) => {
            let wire = wire_of(&definition["variant"], name, case_name)?;
            let case = find(&definition["variant"], "name", case_name)
                .ok_or_else(|| shape(format!("no {name}.{case_name}")))?;
            let carried = match (case.get("type"), payload) {
                (Some(ty), Some(val)) => Some(to_json(api, ty, val)?),
                (None, None) => None,
                _ => return Err(shape(format!("{name}.{case_name} carries the wrong thing"))),
            };
            variant_json(definition, wire, carried)
        }
        _ => Err(shape(format!("a value is no {name}"))),
    }
}

/// The JSON name of an enum or variant case. `unknown` has none: it stands for what a plugin
/// does not know, and cannot go back to the app.
fn wire_of(cases: &Value, name: &str, case: &str) -> Result<Value> {
    let Some(case) = find(cases, "name", case) else {
        return Err(Mismatch::Unknown(format!(
            "this version of the app does not know {name}.{case}"
        )));
    };
    case.get("wire")
        .cloned()
        .ok_or_else(|| Mismatch::Unknown(format!("{name}.unknown is for answers of the app only")))
}

fn variant_json(definition: &Value, wire: Value, carried: Option<Value>) -> Result<Value> {
    let tag = definition.get("tag").map(text).transpose()?;
    let content = definition.get("content").map(text).transpose()?;
    Ok(match (tag, content, carried) {
        (None, _, None) => wire,
        (None, _, Some(json)) => Value::from_iter([(text(&wire)?.to_owned(), json)]),
        (Some(tag), _, None) => Value::from_iter([(tag.to_owned(), wire)]),
        (Some(tag), Some(content), Some(json)) => {
            Value::from_iter([(tag.to_owned(), wire), (content.to_owned(), json)])
        }
        (Some(tag), None, Some(Value::Object(fields))) => {
            let mut object = Map::from_iter([(tag.to_owned(), wire)]);
            object.extend(fields);
            Value::Object(object)
        }
        (Some(_), None, Some(json)) => {
            return Err(shape(format!("{json} cannot stand beside a tag")));
        }
    })
}

/// The daemon's answer as the plugin takes it, in the plugin's own type `wit`: what the plugin
/// does not know is left out, or becomes its `unknown`.
pub(crate) fn to_val(api: &Api, ty: &Value, json: &Value, wit: &Type) -> Result<Val> {
    let unfit = || shape(format!("{json} is no {ty}"));
    if let Some(name) = ty.as_str() {
        return primitive_to_val(name, json).ok_or_else(unfit);
    }
    let (kind, inner) = only(ty)?;
    Ok(match (kind, wit) {
        ("option", Type::Option(own)) if json.is_null() => {
            let _ = own;
            Val::Option(None)
        }
        ("option", Type::Option(own)) => {
            Val::Option(Some(Box::new(to_val(api, inner, json, &own.ty())?)))
        }
        ("list", Type::List(own)) => {
            let item = own.ty();
            let items = json.as_array().ok_or_else(unfit)?.iter();
            Val::List(
                items
                    .map(|json| to_val(api, inner, json, &item))
                    .collect::<Result<_>>()?,
            )
        }
        ("map", Type::List(own)) => {
            let Type::Tuple(pair) = own.ty() else {
                return Err(unfit());
            };
            let value = pair.types().nth(1).ok_or_else(unfit)?;
            let entries = json.as_object().ok_or_else(unfit)?.iter();
            let pairs = entries.map(|(key, json)| {
                Ok(Val::Tuple(vec![
                    Val::String(key.clone()),
                    to_val(api, inner, json, &value)?,
                ]))
            });
            Val::List(pairs.collect::<Result<_>>()?)
        }
        ("ref", wit) => defined_to_val(api, text(inner)?, json, wit)?,
        _ => return Err(shape(format!("the plugin's type does not fit {ty}"))),
    })
}

fn primitive_to_val(name: &str, json: &Value) -> Option<Val> {
    let unsigned = || json.as_u64();
    let signed = || json.as_i64();
    Some(match name {
        "json" => Val::String(json.to_string()),
        "string" => Val::String(json.as_str()?.to_owned()),
        "bool" => Val::Bool(json.as_bool()?),
        "u8" => Val::U8(unsigned()?.try_into().ok()?),
        "u16" => Val::U16(unsigned()?.try_into().ok()?),
        "u32" => Val::U32(unsigned()?.try_into().ok()?),
        "u64" => Val::U64(unsigned()?),
        "s8" => Val::S8(signed()?.try_into().ok()?),
        "s16" => Val::S16(signed()?.try_into().ok()?),
        "s32" => Val::S32(signed()?.try_into().ok()?),
        "s64" => Val::S64(signed()?),
        "f32" => Val::Float32(json.as_f64()? as f32),
        "f64" => Val::Float64(json.as_f64()?),
        _ => return None,
    })
}

fn defined_to_val(api: &Api, name: &str, json: &Value, wit: &Type) -> Result<Val> {
    let definition = definition(api, name)?;
    if let Some(alias) = definition.get("alias") {
        return to_val(api, alias, json, wit);
    }
    match wit {
        Type::Record(record) => {
            let mut fields = Vec::new();
            for own in record.fields() {
                let Some(field) = find(&definition["record"], "name", own.name) else {
                    if matches!(own.ty, Type::Option(_)) {
                        fields.push((own.name.to_owned(), Val::Option(None)));
                        continue;
                    }
                    return Err(Mismatch::Unknown(format!(
                        "this version of the app has no {name}.{}",
                        own.name
                    )));
                };
                let json = json.get(text(&field["wire"])?).unwrap_or(&Value::Null);
                let val = to_val(api, &field["type"], json, &own.ty)
                    .map_err(|error| within(error, &format!("{name}.{}", own.name)))?;
                fields.push((own.name.to_owned(), val));
            }
            Ok(Val::Record(fields))
        }
        Type::Enum(own) => {
            let wire = json
                .as_str()
                .ok_or_else(|| shape(format!("{json} is no {name}")))?;
            let case =
                find(&definition["enum"], "wire", wire).and_then(|case| case["name"].as_str());
            let has = |case: &str| own.names().any(|own| own == case);
            match [case.unwrap_or("unknown"), "unknown"]
                .into_iter()
                .find(|case| has(case))
            {
                Some(case) => Ok(Val::Enum(case.to_owned())),
                None => Err(Mismatch::Unknown(format!(
                    "this plugin does not know {name}.{wire}"
                ))),
            }
        }
        Type::Variant(own) => {
            let cases = &definition["variant"];
            let tag = definition.get("tag").map(text).transpose()?;
            let content = definition.get("content").map(text).transpose()?;
            let (wire, carried) = match (tag, json) {
                (Some(tag), json) => {
                    let wire = json[tag]
                        .as_str()
                        .ok_or_else(|| shape(format!("{json} has no {tag}")))?;
                    (wire, content.map_or(json, |content| &json[content]))
                }
                (None, Value::String(wire)) => (wire.as_str(), &Value::Null),
                (None, json) => only(json)?,
            };
            let case = find(cases, "wire", wire);
            let case_name = case
                .and_then(|case| case["name"].as_str())
                .unwrap_or("unknown");
            let Some(own_case) = own.cases().find(|own| own.name == case_name) else {
                if own.cases().any(|own| own.name == "unknown") {
                    return Ok(Val::Variant("unknown".to_owned(), None));
                }
                return Err(Mismatch::Unknown(format!(
                    "this plugin does not know {name}.{wire}"
                )));
            };
            let payload = match (case.and_then(|case| case.get("type")), own_case.ty) {
                (Some(ty), Some(own)) => Some(Box::new(to_val(api, ty, carried, &own)?)),
                (None, None) => None,
                _ => return Err(shape(format!("{name}.{case_name} carries the wrong thing"))),
            };
            Ok(Val::Variant(case_name.to_owned(), payload))
        }
        _ => Err(shape(format!(
            "{name} is another kind of type in this plugin"
        ))),
    }
}

fn within(error: Mismatch, place: &str) -> Mismatch {
    match error {
        Mismatch::Unknown(message) => Mismatch::Unknown(message),
        Mismatch::Shape(message) => Mismatch::Shape(format!("{place}: {message}")),
    }
}

fn definition<'a>(api: &'a Api, name: &str) -> Result<&'a Value> {
    api.definition(name)
        .ok_or_else(|| shape(format!("api.json has no type {name}")))
}

fn text(json: &Value) -> Result<&str> {
    json.as_str()
        .ok_or_else(|| shape(format!("{json} is no text")))
}

fn only(json: &Value) -> Result<(&str, &Value)> {
    let object = json
        .as_object()
        .ok_or_else(|| shape(format!("{json} is no object")))?;
    match object.iter().next() {
        Some((key, value)) if object.len() == 1 => Ok((key, value)),
        _ => Err(shape(format!("{json} is not an object of one key"))),
    }
}

fn find<'a>(members: &'a Value, key: &str, value: &str) -> Option<&'a Value> {
    members
        .as_array()?
        .iter()
        .find(|member| member[key] == value)
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
