//! What a plugin may import and must export: the plugin API, and of WASI only what Rust's standard
//! library imports, `wasi:cli` and `wasi:clocks` 0.3.

use std::collections::BTreeSet;

use wasmtime::Engine;
use wasmtime::component::Component;

pub struct World {
    pub api: usize,
    pub wasi: BTreeSet<String>,
    pub exports: BTreeSet<String>,
    pub problems: Vec<String>,
}

pub fn check(engine: &Engine, component: &Component, kind: &str) -> World {
    let ty = component.component_type();
    let mut world = World {
        api: 0,
        wasi: BTreeSet::new(),
        exports: BTreeSet::new(),
        problems: Vec::new(),
    };
    for (name, _) in ty.imports(engine) {
        if name.starts_with("claude-manager:plugin/") && name.ends_with("@1.0.0") {
            world.api += 1;
        } else if (name.starts_with("wasi:cli/") || name.starts_with("wasi:clocks/"))
            && name.contains("@0.3.")
        {
            world
                .wasi
                .insert(name.split('/').next().unwrap_or(name).to_owned());
        } else if name.starts_with("wasi:random/") {
            world.problems.push(format!(
                "imports {name}, which the app does not give plugins: Rust's std::collections::HashMap \
                 seeds itself from it; use BTreeMap, or a HashMap with a fixed hasher"
            ));
        } else {
            world.problems.push(format!(
                "imports {name}, which the app does not give plugins"
            ));
        }
    }
    world.exports = ty
        .exports(engine)
        .map(|(name, _)| name.to_owned())
        .collect();
    let mut wanted = vec![
        "claude-manager:plugin/lifecycle@1.0.0",
        "claude-manager:plugin/ui-messages@1.0.0",
    ];
    match kind {
        "app" => {}
        "account" => wanted.push("claude-manager:plugin/tools@1.0.0"),
        other => world.problems.push(format!(
            "the manifest's kind {other:?} is neither app nor account"
        )),
    }
    let wanted: BTreeSet<String> = wanted.into_iter().map(str::to_owned).collect();
    if world.exports != wanted {
        world.problems.push(format!(
            "exports {:?}; a plugin of kind {kind} exports {:?}",
            world.exports, wanted
        ));
    }
    world
}
