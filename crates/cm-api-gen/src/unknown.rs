//! Gives what plugins are told a case for what they can't know yet. Most releases of the daemon add
//! cases, and a WIT enum has no room for one that came after the plugin was built: without
//! `unknown` a single new value would fail the whole answer.

use std::collections::{BTreeMap, BTreeSet};

use crate::model::{Case, EventDef, Interface, Shape, TypeDef};

const NAME: &str = "unknown";
const DOCS: &str = "One that came after the version of the API the plugin was built for.";

/// Adds the case to the enums and variants of answers and events, unless the daemon has it itself.
pub fn add(types: &mut BTreeMap<String, TypeDef>, interfaces: &[Interface], events: &[EventDef]) {
    for name in told(types, interfaces, events) {
        let Some(definition) = types.get_mut(&name) else {
            continue;
        };
        if let Shape::Enum { cases } | Shape::Variant { cases, .. } = &mut definition.shape
            && !cases.iter().any(|case| case.name == NAME)
        {
            cases.push(Case {
                name: NAME.to_owned(),
                wire: None,
                ty: None,
                docs: DOCS.to_owned(),
            });
        }
    }
}

/// The types of answers and events, with those in them.
fn told(
    types: &BTreeMap<String, TypeDef>,
    interfaces: &[Interface],
    events: &[EventDef],
) -> BTreeSet<String> {
    let functions = interfaces.iter().flat_map(|entry| &entry.functions);
    let answers = functions.filter_map(|function| function.result.as_ref());
    let payloads = events.iter().filter_map(|event| event.payload.as_ref());
    let mut named = Vec::new();
    for ty in answers.chain(payloads) {
        ty.references(&mut named);
    }
    let mut told = BTreeSet::new();
    while let Some(name) = named.pop() {
        if told.insert(name.to_owned())
            && let Some(definition) = types.get(name)
        {
            definition.references(&mut named);
        }
    }
    told
}
