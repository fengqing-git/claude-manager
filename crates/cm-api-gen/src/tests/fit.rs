//! Reads the daemon's JSON by `api.json` alone, as the plugin host does.

use std::collections::BTreeSet;

use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

use super::EVERYTHING;
use crate::model::{Case, Field, Shape, Tagging, Type};

#[derive(Default)]
pub struct Reader {
    /// Each `<type>.<field>` that had a value.
    pub seen: BTreeSet<String>,
}

impl Reader {
    /// Why the JSON is no value of the public type; `None` when it is one.
    pub fn misfit(&mut self, ty: &Type, json: &Value) -> Option<String> {
        let is_fit = match ty {
            Type::Bool => json.is_boolean(),
            Type::U8 => is::<u8>(json),
            Type::U16 => is::<u16>(json),
            Type::U32 => is::<u32>(json),
            Type::U64 => is::<u64>(json),
            Type::S8 => is::<i8>(json),
            Type::S16 => is::<i16>(json),
            Type::S32 => is::<i32>(json),
            Type::S64 => is::<i64>(json),
            Type::F32 | Type::F64 => json.is_number(),
            Type::String => json.is_string(),
            Type::Json => true,
            Type::Option(_) if json.is_null() => true,
            Type::Option(inner) => return self.misfit(inner, json),
            Type::List(item) => match json {
                Value::Array(items) => {
                    return items.iter().find_map(|json| self.misfit(item, json));
                }
                _ => false,
            },
            Type::Map(value) => match json {
                Value::Object(entries) => {
                    return entries.values().find_map(|json| self.misfit(value, json));
                }
                _ => false,
            },
            Type::Ref(name) => return self.defined(name, json),
        };
        (!is_fit).then(|| format!("{json} is no {ty:?}"))
    }

    fn defined(&mut self, name: &str, json: &Value) -> Option<String> {
        let unfit = || Some(format!("{json} is no {name}"));
        match (&EVERYTHING.types[name].shape, json) {
            (Shape::Alias { alias }, json) => self.misfit(alias, json),
            (Shape::Record { record }, Value::Object(object)) => {
                self.fields(name, record, object, None)
            }
            (Shape::Enum { cases }, Value::String(wire)) => {
                let is_known = cases.iter().any(|case| case.wire.as_ref() == Some(wire));
                (!is_known).then(unfit).flatten()
            }
            (Shape::Variant { cases, tagging }, json) => self
                .variant(name, cases, tagging, json)
                .unwrap_or_else(unfit),
            _ => unfit(),
        }
    }

    /// `tag` is the key of the variant the record is in.
    fn fields(
        &mut self,
        name: &str,
        record: &[Field],
        object: &Map<String, Value>,
        tag: Option<&str>,
    ) -> Option<String> {
        let unknown = object.iter().find(|(key, value)| {
            let is_known = record.iter().any(|field| field.wire == **key);
            !is_known && !value.is_null() && Some(key.as_str()) != tag
        });
        if let Some((key, _)) = unknown {
            return Some(format!("{name} has no {key}"));
        }
        record.iter().find_map(|field| {
            let place = format!("{name}.{}", field.name);
            let json = object.get(&field.wire).unwrap_or(&Value::Null);
            if let Some(misfit) = self.misfit(&field.ty, json) {
                return Some(format!("{place}: {misfit}"));
            }
            if !json.is_null() {
                self.seen.insert(place);
            }
            None
        })
    }

    /// `None` when the JSON names no case.
    fn variant(
        &mut self,
        name: &str,
        cases: &[Case],
        tagging: &Tagging,
        json: &Value,
    ) -> Option<Option<String>> {
        let find = |wire: &str| cases.iter().find(|case| case.wire.as_deref() == Some(wire));
        let Some(tag) = &tagging.tag else {
            let (wire, carried) = match json {
                Value::String(wire) => (wire, &Value::Null),
                Value::Object(object) if object.len() == 1 => object.iter().next()?,
                _ => return None,
            };
            let ty = find(wire)?.ty.as_ref();
            return Some(match ty {
                Some(ty) => self.misfit(ty, carried),
                None => (!carried.is_null()).then(|| format!("{name}.{wire} carries {carried}")),
            });
        };
        let object = json.as_object()?;
        let case = find(object.get(tag)?.as_str()?)?;
        match (&case.ty, &tagging.content) {
            (None, _) => Some(self.fields(name, &[], object, Some(tag))),
            (Some(ty), Some(content)) => {
                Some(self.misfit(ty, object.get(content).unwrap_or(&Value::Null)))
            }
            (Some(Type::Ref(carried)), None) => match &EVERYTHING.types[carried].shape {
                Shape::Record { record } => Some(self.fields(carried, record, object, Some(tag))),
                _ => None,
            },
            (Some(_), None) => None,
        }
    }
}

fn is<T: DeserializeOwned>(json: &Value) -> bool {
    serde_json::from_value::<T>(json.clone()).is_ok()
}
