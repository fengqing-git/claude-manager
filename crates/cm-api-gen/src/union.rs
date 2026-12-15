//! How ts-rs writes the cases of an enum for each way serde has of telling them apart.

use crate::model::Tagging;
use crate::ts::{Key, Ts};

pub struct Member<'a> {
    pub wire: &'a str,
    pub payload: Payload<'a>,
    pub tagging: Tagging,
}

pub enum Payload<'a> {
    Nothing,
    /// The case's own fields.
    Keys(&'a [Key]),
    Type(&'a Ts),
}

/// `None` for a member that names no case.
pub fn member(ty: &Ts) -> Option<Member<'_>> {
    let external = |wire, payload| Member {
        wire,
        payload,
        tagging: Tagging::default(),
    };
    match ty {
        // "stopped"
        Ts::Literal(wire) => Some(external(wire, Payload::Nothing)),
        Ts::Object(keys) => {
            let (first, rest) = keys.split_first()?;
            match (&first.ty, rest) {
                // { "kind": "stopped", … }
                (Ts::Literal(wire), rest) if first.is_quoted => {
                    Some(tagged(&first.name, wire, rest))
                }
                // { "http": … }
                (ty, []) if first.is_quoted => Some(external(&first.name, carried(ty))),
                _ => None,
            }
        }
        // { "kind": "tool" } & ToolCall
        Ts::Intersection(parts) => {
            let [Ts::Object(keys), rest] = parts.as_slice() else {
                return None;
            };
            let [tag] = keys.as_slice() else {
                return None;
            };
            let Ts::Literal(wire) = &tag.ty else {
                return None;
            };
            Some(Member {
                payload: carried(rest),
                ..tagged(&tag.name, wire, &[])
            })
        }
        _ => None,
    }
}

fn tagged<'a>(tag: &str, wire: &'a str, rest: &'a [Key]) -> Member<'a> {
    let (payload, content) = match rest {
        [] => (Payload::Nothing, None),
        // { "kind": "set", "value": … }
        [content] if content.is_quoted => (carried(&content.ty), Some(content.name.clone())),
        keys => (Payload::Keys(keys), None),
    };
    Member {
        wire,
        payload,
        tagging: Tagging {
            tag: Some(tag.to_owned()),
            content,
        },
    }
}

fn carried(ty: &Ts) -> Payload<'_> {
    match ty {
        Ts::Object(keys) => Payload::Keys(keys),
        ty => Payload::Type(ty),
    }
}
