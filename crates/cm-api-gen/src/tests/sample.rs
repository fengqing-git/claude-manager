//! JSON made from the public types alone.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value, json};

use super::EVERYTHING;
use crate::model::{Case, Shape, Tagging, Type};

/// Makes JSON of the public types, taking turns wherever there is a choice.
#[derive(Default)]
pub struct Sampler<'a> {
    is_started: bool,
    /// How often each place with a choice was met, and how many choices it has.
    turns: BTreeMap<String, (usize, usize)>,
    /// Each `<type>.<field>` that was given a value.
    pub made: BTreeSet<String>,
    /// The places of whole numbers below 64 bits that were met.
    pub numbers: BTreeSet<String>,
    too_big: Option<&'a str>,
}

impl<'a> Sampler<'a> {
    /// With a number its type has no room for at `place`, one of `numbers`.
    pub fn too_big_at(place: &'a str) -> Self {
        Self {
            too_big: Some(place),
            ..Self::default()
        }
    }

    /// The next sample, with `null` for no type; `None` once each enum and variant had every case
    /// and each key was there and was not.
    pub fn next(&mut self, ty: Option<&Type>, place: &str) -> Option<Value> {
        let is_done = self.turns.values().all(|(met, choices)| met >= choices);
        if std::mem::replace(&mut self.is_started, true) && is_done {
            return None;
        }
        Some(ty.map_or(Value::Null, |ty| self.sample(ty, place)))
    }

    fn choose(&mut self, place: &str, choices: usize) -> usize {
        let (met, _) = self.turns.entry(place.to_owned()).or_insert((0, choices));
        *met += 1;
        (*met - 1) % choices
    }

    fn sample(&mut self, ty: &Type, place: &str) -> Value {
        match ty {
            Type::Bool => json!(self.choose(place, 2) == 0),
            Type::U8 => self.number(place, u8::MAX.into()),
            Type::U16 => self.number(place, u16::MAX.into()),
            Type::U32 => self.number(place, u32::MAX.into()),
            Type::S8 => self.number(place, i8::MAX.into()),
            Type::S16 => self.number(place, i16::MAX.into()),
            Type::S32 => self.number(place, i32::MAX.into()),
            Type::U64 => json!([u64::MAX, 0][self.choose(place, 2)]),
            Type::S64 => json!([i64::MIN, 0][self.choose(place, 2)]),
            Type::F32 | Type::F64 => json!([1.5, 0.0][self.choose(place, 2)]),
            Type::String => json!(text(place)),
            Type::Json => json!({"any": [1, null]}),
            Type::List(item) => match self.choose(&format!("{place}[]"), 2) {
                0 => json!([self.sample(item, place)]),
                _ => json!([]),
            },
            Type::Option(inner) => match self.choose(&format!("{place}?"), 2) {
                0 => self.sample(inner, place),
                _ => Value::Null,
            },
            Type::Map(value) => match self.choose(&format!("{place}{{}}"), 2) {
                0 => json!({"key": self.sample(value, place)}),
                _ => json!({}),
            },
            Type::Ref(name) => self.defined(name),
        }
    }

    fn number(&mut self, place: &str, most: i64) -> Value {
        self.numbers.insert(place.to_owned());
        if self.too_big == Some(place) {
            return json!(most + 1);
        }
        let least = match place {
            "slot" | "proxy.port" => 1,
            _ => 0,
        };
        json!([most, least][self.choose(place, 2)])
    }

    fn defined(&mut self, name: &str) -> Value {
        match &EVERYTHING.types[name].shape {
            Shape::Alias { alias } => self.sample(alias, name),
            Shape::Record { record } => {
                let mut object = Map::new();
                for field in record {
                    let place = format!("{name}.{}", field.name);
                    let value = self.sample(&field.ty, &place);
                    if !value.is_null() {
                        self.made.insert(place);
                    } else if field.optional {
                        continue;
                    }
                    object.insert(field.wire.clone(), value);
                }
                Value::Object(object)
            }
            Shape::Enum { cases } => json!(self.case(name, cases).wire),
            Shape::Variant { cases, tagging } => {
                let case = self.case(name, cases);
                self.variant(case, tagging, name)
            }
        }
    }

    /// The next case JSON can have.
    fn case<'c>(&mut self, name: &str, cases: &'c [Case]) -> &'c Case {
        let cases: Vec<&Case> = cases.iter().filter(|case| case.wire.is_some()).collect();
        cases[self.choose(name, cases.len())]
    }

    fn variant(&mut self, case: &Case, tagging: &Tagging, place: &str) -> Value {
        let carried = case.ty.as_ref().map(|ty| self.sample(ty, place));
        let Some(tag) = &tagging.tag else {
            return match (&case.wire, carried) {
                (Some(wire), Some(carried)) => json!({wire: carried}),
                (wire, _) => json!(wire),
            };
        };
        let mut object = Map::from_iter([(tag.clone(), json!(case.wire))]);
        match (carried, &tagging.content) {
            (None, _) => {}
            (Some(carried), Some(content)) => {
                object.insert(content.clone(), carried);
            }
            (Some(Value::Object(fields)), None) => object.extend(fields),
            (Some(other), None) => panic!("{place}.{} puts {other} beside its tag", case.name),
        }
        Value::Object(object)
    }
}

/// A text the daemon takes in that place.
fn text(place: &str) -> &'static str {
    match place {
        "timestamp" => "2026-12-12T09:30:00Z",
        "timezone" | "proxy-location-override.timezone" => "Asia/Taipei",
        "locale" => "zh_TW.UTF-8",
        "claude-version" => "2.1.325",
        "host" => "example.com",
        "crew-metric-day.day" => "2026-12-12",
        "proxy-location-override.exit-ip" => "203.0.113.7",
        "proxy-location-override.country-code" => "TW",
        "voice-proxy" => "direct",
        "claude-organization.id"
        | "cross-account-consent.organization"
        | "set-cross-account-consent.organization"
        | "desktop-account-dialog.organization" => "0192f0c1-2345-7abc-8def-0123456789ab",
        _ if place.ends_with("-id") || place.ends_with(".uuid") => {
            "0192f0c1-2345-7abc-8def-0123456789ab"
        }
        _ => "text",
    }
}
