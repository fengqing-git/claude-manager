//! The plugin API as `api.json` has it (`api/README.md`).

use std::collections::BTreeMap;

use cm_proto::plugin_api::{Access, RateGroup, Scope};
use serde::Serialize;

pub const SCHEMA: u32 = 1;
pub const PACKAGE: &str = "claude-manager:plugin@1.0.0";

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Api {
    pub schema: u32,
    pub package: &'static str,
    pub interfaces: Vec<Interface>,
    /// By public name.
    pub types: BTreeMap<String, TypeDef>,
    pub events: Vec<EventDef>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Interface {
    pub name: &'static str,
    pub functions: Vec<Function>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Function {
    pub api: &'static str,
    pub wit: String,
    pub method: &'static str,
    pub scope: Scope,
    pub access: Access,
    pub rate: RateGroup,
    pub params: Option<Type>,
    pub result: Option<Type>,
    pub docs: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EventDef {
    /// What plugins subscribe to and hear.
    pub api: &'static str,
    /// The daemon's own name.
    pub event: &'static str,
    pub scope: Scope,
    pub payload: Option<Type>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub docs: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Type {
    Bool,
    U8,
    U16,
    U32,
    U64,
    S8,
    S16,
    S32,
    S64,
    F32,
    F64,
    String,
    /// Any JSON value, passed as its text.
    Json,
    List(Box<Type>),
    Option(Box<Type>),
    /// An object with any text as keys.
    Map(Box<Type>),
    Ref(String),
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TypeDef {
    #[serde(flatten)]
    pub shape: Shape,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub docs: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum Shape {
    Alias {
        alias: Type,
    },
    Record {
        record: Vec<Field>,
    },
    Enum {
        #[serde(rename = "enum")]
        cases: Vec<Case>,
    },
    Variant {
        #[serde(rename = "variant")]
        cases: Vec<Case>,
        #[serde(flatten)]
        tagging: Tagging,
    },
}

/// Where JSON says which case a variant is. Without a `tag`, a case is its name alone, or an
/// object whose one key is its name.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Tagging {
    /// The key that holds the case's name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
    /// The key that holds what the case carries; without it, that stands beside the tag.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Field {
    pub name: String,
    /// Its key in JSON.
    pub wire: String,
    #[serde(rename = "type")]
    pub ty: Type,
    /// The key is left out when there is no value, rather than `null`.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub optional: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub docs: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Case {
    pub name: String,
    /// Its name in JSON; none for the `unknown` of [`crate::unknown`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wire: Option<String>,
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    pub ty: Option<Type>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub docs: String,
}

impl TypeDef {
    /// The public types it names.
    pub fn references<'a>(&'a self, found: &mut Vec<&'a str>) {
        match &self.shape {
            Shape::Alias { alias } => alias.references(found),
            Shape::Record { record } => {
                for field in record {
                    field.ty.references(found);
                }
            }
            Shape::Enum { cases } | Shape::Variant { cases, .. } => {
                for ty in cases.iter().filter_map(|case| case.ty.as_ref()) {
                    ty.references(found);
                }
            }
        }
    }
}

impl Type {
    /// Whether what is in it, after lists and options, is JSON text.
    pub fn is_json(&self) -> bool {
        match self {
            Self::Json => true,
            Self::List(inner) | Self::Option(inner) | Self::Map(inner) => inner.is_json(),
            _ => false,
        }
    }

    /// The public types it names.
    pub fn references<'a>(&'a self, found: &mut Vec<&'a str>) {
        match self {
            Self::Ref(name) => found.push(name),
            Self::List(inner) | Self::Option(inner) | Self::Map(inner) => inner.references(found),
            _ => {}
        }
    }
}
