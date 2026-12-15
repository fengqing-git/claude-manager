//! Checks the API made from the repository these tests are in.

mod fit;
mod methods;
mod package;
mod reach;
mod sample;
mod shapes;
mod stable;
mod wire;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use cm_proto::plugin_api::{self, Access, EventExposure, Exposed, ExposedEvent, Exposure, Scope};
use pretty_assertions::assert_eq;

use crate::api;
use crate::model::{Api, Function};
use crate::repository::Repository;
use crate::table::table;

static API: LazyLock<Api> =
    LazyLock::new(|| build(plugin_api::exposed(), plugin_api::exposed_events()));

/// The API with everything open that can be: what holds for it keeps holding when grades change.
static EVERYTHING: LazyLock<Api> = LazyLock::new(|| {
    let methods = plugin_api::exposed().iter().filter(|entry| !entry.stream);
    let methods: Vec<Exposed> = methods
        .filter(|entry| !TWO_ACCOUNTS.contains(&entry.method))
        .map(|entry| Exposed {
            exposure: match entry.exposure {
                Exposure::Never => Exposure::Plugin {
                    scope: Scope::Settings,
                    access: Access::Read,
                    api: entry.method,
                },
                open => open,
            },
            ..*entry
        })
        .collect();
    let events: Vec<ExposedEvent> = plugin_api::exposed_events()
        .iter()
        .filter(|entry| !TWO_ACCOUNTS.contains(&entry.event))
        .map(|entry| ExposedEvent {
            exposure: match entry.exposure {
                EventExposure::Never => EventExposure::Plugin {
                    scope: Scope::Settings,
                    api: entry.event,
                },
                open => open,
            },
            ..*entry
        })
        .collect();
    build(&methods, &events)
});

/// Their type has both an `instance` and an `account`, so that opening one takes a name for it in
/// `overrides.toml` first.
const TWO_ACCOUNTS: [&str; 3] = [
    "feedback.claudeGet",
    "feedback.claudeList",
    "feedback.claudeSent",
];

fn build(methods: &[Exposed], events: &[ExposedEvent]) -> Api {
    api::build(&repository(), methods, events).unwrap()
}

fn repository() -> Repository {
    Repository::read(&root()).unwrap()
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn functions(api: &Api) -> impl Iterator<Item = &Function> {
    let interfaces = api.interfaces.iter();
    interfaces.flat_map(|interface| &interface.functions)
}

#[test]
fn holds_every_open_method_and_event_and_no_other() {
    let methods: BTreeSet<&str> = functions(&API).map(|function| function.method).collect();
    let open = plugin_api::exposed()
        .iter()
        .filter(|entry| entry.exposure != Exposure::Never);
    assert_eq!(methods, open.map(|entry| entry.method).collect());

    let events: BTreeSet<(&str, &str)> = API
        .events
        .iter()
        .map(|event| (event.api, event.event))
        .collect();
    let heard = plugin_api::exposed_events().iter().filter_map(|entry| {
        let api = entry.exposure.api()?;
        Some((api, entry.event))
    });
    assert_eq!(events, heard.collect());
}

#[test]
fn the_table_lists_each_method_and_event_once() {
    let (methods, events) = (plugin_api::exposed(), plugin_api::exposed_events());
    let table = table(&API, methods, events);
    let first_cells = table.lines().filter_map(|line| {
        let line = line.strip_prefix("| `").or(line.strip_prefix("- `"))?;
        line.split('`').next()
    });
    let mut listed: Vec<&str> = first_cells.collect();
    listed.sort_unstable();
    let methods = methods.iter().map(|entry| entry.method);
    let mut all: Vec<&str> = methods
        .chain(events.iter().map(|entry| entry.event))
        .collect();
    all.sort_unstable();
    assert_eq!(listed, all);
}
