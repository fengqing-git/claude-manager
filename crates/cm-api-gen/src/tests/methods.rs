//! Five methods as plugins get them, each with the types it uses.

use std::collections::BTreeMap;

use super::API;
use crate::model::Api;
use crate::{json, wit};

#[test]
fn five_methods_read_as_they_did() {
    for method in [
        "instance.stopAll",
        "instance.quota",
        "proxy.delete",
        "chat.itemText",
        "sshServer.list",
    ] {
        let excerpt = excerpt(method);
        let mut text = json::text(&excerpt).unwrap();
        for (name, file) in wit::files(&excerpt) {
            text.push_str(&format!("\n=== {name}\n{file}"));
        }
        insta::assert_snapshot!(method, text);
    }
}

/// What the API has for one method.
fn excerpt(method: &str) -> Api {
    let mut interfaces = API.interfaces.clone();
    for interface in &mut interfaces {
        interface
            .functions
            .retain(|function| function.method == method);
    }
    interfaces.retain(|interface| !interface.functions.is_empty());

    let mut types = BTreeMap::new();
    let mut named: Vec<&str> = interfaces.iter().flat_map(wit::used_types).collect();
    while let Some(name) = named.pop() {
        let definition = &API.types[name];
        definition.references(&mut named);
        types.insert(name.to_owned(), definition.clone());
    }
    Api {
        types,
        events: Vec::new(),
        interfaces: interfaces.clone(),
        ..*API
    }
}
