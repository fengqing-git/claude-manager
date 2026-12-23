//! What events carry comes as the app's JSON; this reads it into the API's types by the rules
//! of `api/README.md`: keys by their JSON names, `null` and missing keys as `None`, unknown keys
//! left out, and values the plugin's types do not have as the case `Unknown`.

use std::fmt;

use serde_json::{Map, Value};

/// A type that can be read from the app's JSON.
pub trait FromWire: Sized {
    fn from_wire(json: &Value) -> Result<Self, WireError>;
}

/// JSON that does not fit the type it was read as.
#[derive(Debug, Clone)]
pub struct WireError {
    path: Vec<String>,
    problem: String,
}

impl WireError {
    pub(crate) fn new(problem: impl Into<String>) -> Self {
        Self {
            path: Vec::new(),
            problem: problem.into(),
        }
    }

    fn expected(what: &str, got: &Value) -> Self {
        let got = match got {
            Value::Null => "null",
            Value::Bool(_) => "a boolean",
            Value::Number(_) => "a number",
            Value::String(_) => "a string",
            Value::Array(_) => "an array",
            Value::Object(_) => "an object",
        };
        Self::new(format!("expected {what}, got {got}"))
    }

    // Only for types whose cases are all known; none of those events carry now.
    #[allow(dead_code)]
    pub(crate) fn unknown_case(ty: &str, case: &str) -> Self {
        Self::new(format!("{ty} has no case {case:?}"))
    }

    fn at(mut self, key: impl Into<String>) -> Self {
        self.path.push(key.into());
        self
    }
}

impl fmt::Display for WireError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.path.is_empty() {
            return f.write_str(&self.problem);
        }
        let path: Vec<&str> = self.path.iter().rev().map(String::as_str).collect();
        write!(f, "{}: {}", path.join("."), self.problem)
    }
}

impl std::error::Error for WireError {}

impl FromWire for Value {
    fn from_wire(json: &Value) -> Result<Self, WireError> {
        Ok(json.clone())
    }
}

impl FromWire for String {
    fn from_wire(json: &Value) -> Result<Self, WireError> {
        json.as_str()
            .map(str::to_owned)
            .ok_or_else(|| WireError::expected("a string", json))
    }
}

impl FromWire for bool {
    fn from_wire(json: &Value) -> Result<Self, WireError> {
        json.as_bool()
            .ok_or_else(|| WireError::expected("a boolean", json))
    }
}

macro_rules! integers {
    ($($ty:ty => $read:ident),*) => {$(
        impl FromWire for $ty {
            fn from_wire(json: &Value) -> Result<Self, WireError> {
                json.$read()
                    .and_then(|value| <$ty>::try_from(value).ok())
                    .ok_or_else(|| WireError::expected(concat!("a number that fits ", stringify!($ty)), json))
            }
        }
    )*};
}

integers!(u8 => as_u64, u16 => as_u64, u32 => as_u64, u64 => as_u64, i8 => as_i64, i16 => as_i64, i32 => as_i64, i64 => as_i64);

impl FromWire for f64 {
    fn from_wire(json: &Value) -> Result<Self, WireError> {
        json.as_f64()
            .ok_or_else(|| WireError::expected("a number", json))
    }
}

impl FromWire for f32 {
    fn from_wire(json: &Value) -> Result<Self, WireError> {
        f64::from_wire(json).map(|value| value as f32)
    }
}

// The generated readers in `generated/wire.rs` are made of these.

static NULL: Value = Value::Null;

pub(crate) fn de<T: FromWire>(json: &Value) -> Result<T, WireError> {
    T::from_wire(json)
}

/// The JSON text of a value of type `json`.
#[allow(dead_code)]
pub(crate) fn json_text(json: &Value) -> Result<String, WireError> {
    Ok(json.to_string())
}

pub(crate) fn opt<T>(
    read: impl Fn(&Value) -> Result<T, WireError>,
) -> impl Fn(&Value) -> Result<Option<T>, WireError> {
    move |json: &Value| {
        if json.is_null() {
            Ok(None)
        } else {
            read(json).map(Some)
        }
    }
}

pub(crate) fn list<T>(
    read: impl Fn(&Value) -> Result<T, WireError>,
) -> impl Fn(&Value) -> Result<Vec<T>, WireError> {
    move |json: &Value| {
        let items = json
            .as_array()
            .ok_or_else(|| WireError::expected("an array", json))?;
        items
            .iter()
            .enumerate()
            .map(|(index, item)| read(item).map_err(|error| error.at(index.to_string())))
            .collect()
    }
}

pub(crate) fn map<T>(
    read: impl Fn(&Value) -> Result<T, WireError>,
) -> impl Fn(&Value) -> Result<Vec<(String, T)>, WireError> {
    move |json: &Value| {
        let entries = json
            .as_object()
            .ok_or_else(|| WireError::expected("an object", json))?;
        entries
            .iter()
            .map(|(key, value)| {
                Ok((
                    key.clone(),
                    read(value).map_err(|error| error.at(key.as_str()))?,
                ))
            })
            .collect()
    }
}

pub(crate) fn object<'a>(json: &'a Value, ty: &str) -> Result<&'a Map<String, Value>, WireError> {
    json.as_object()
        .ok_or_else(|| WireError::expected(&format!("an object ({ty})"), json))
}

pub(crate) fn field<T>(
    object: &Map<String, Value>,
    key: &str,
    read: impl Fn(&Value) -> Result<T, WireError>,
) -> Result<T, WireError> {
    read(object.get(key).unwrap_or(&NULL)).map_err(|error| error.at(key))
}

pub(crate) fn text<'a>(json: &'a Value, ty: &str) -> Result<&'a str, WireError> {
    json.as_str()
        .ok_or_else(|| WireError::expected(&format!("a string ({ty})"), json))
}

/// The case of a variant and what it carries, for each of the ways `api/README.md` writes them.
pub(crate) fn tagged<'a>(
    json: &'a Value,
    ty: &str,
    tag: Option<&str>,
    content: Option<&str>,
) -> Result<(&'a str, &'a Value), WireError> {
    let Some(tag) = tag else {
        return match json {
            Value::String(case) => Ok((case, &NULL)),
            Value::Object(object) if object.len() == 1 => {
                let (case, payload) = object.iter().next().expect("one entry");
                Ok((case, payload))
            }
            other => Err(WireError::expected(
                &format!("a string or an object of one key ({ty})"),
                other,
            )),
        };
    };
    let object = object(json, ty)?;
    let case = text(object.get(tag).unwrap_or(&NULL), ty).map_err(|error| error.at(tag))?;
    let payload = match content {
        Some(content) => object.get(content).unwrap_or(&NULL),
        None => json,
    };
    Ok((case, payload))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::bindings::claude_manager::plugin::types::{CrewStop, CrewStopCause};

    /// An app that is newer than the plugin may name causes the plugin came before.
    #[test]
    fn a_cause_from_a_later_app_is_unknown_and_the_rest_still_arrives() {
        let stop = |cause: Value| {
            CrewStop::from_wire(&json!({
                "reason": "cannot_start",
                "detail": "why",
                "cause": cause,
                "aKeyFromALaterApp": 1,
            }))
            .unwrap()
        };
        let later = stop(json!("a_cause_from_a_later_app"));
        assert!(matches!(later.cause, Some(CrewStopCause::Unknown)));
        assert_eq!(later.detail.as_deref(), Some("why"));
        assert!(matches!(
            stop(json!("network")).cause,
            Some(CrewStopCause::Network)
        ));
        assert!(stop(Value::Null).cause.is_none());
    }
}
