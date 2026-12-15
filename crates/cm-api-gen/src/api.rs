//! Puts the open methods and events of the method table together with their types.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap};

use cm_proto::plugin_api::{EventExposure, Exposed, ExposedEvent, Exposure, Scope};
use thiserror::Error;

use crate::model::{Api, EventDef, Function, Interface, PACKAGE, SCHEMA};
use crate::names::{is_name, kebab};
use crate::prose::Prose;
use crate::repository::Repository;
use crate::ts::Ts;
use crate::types::{TypeError, Types};
use crate::union::{Payload, member};
use crate::{unknown, wit};

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ApiError {
    #[error("{method}")]
    Method {
        method: &'static str,
        #[source]
        source: TypeError,
    },
    #[error("the event {event}")]
    Event {
        event: &'static str,
        #[source]
        source: TypeError,
    },
    #[error("{0} is a stream, which no function answers with")]
    Stream(&'static str),
    #[error("'just gen' wrote no event {0}")]
    MissingEvent(&'static str),
    #[error("{api} has no name of its own in the interface {interface}: {name:?}")]
    FunctionName {
        api: &'static str,
        interface: &'static str,
        name: String,
    },
}

/// The interface a scope's methods are in: one for the scopes that read and write the same
/// things.
fn interface(scope: Scope) -> &'static str {
    match scope {
        Scope::AccountsRead | Scope::AccountsControl => "accounts",
        Scope::ChatRead | Scope::ChatSend => "chats",
        Scope::CrewRead | Scope::CrewWrite => "crew",
        Scope::Proxies => "proxies",
        Scope::Folders => "folders",
        Scope::Mcp => "mcp",
        Scope::Ssh => "ssh",
        Scope::Browser => "browser",
        Scope::SharePages => "share-pages",
        Scope::Settings => "settings",
    }
}

/// `accounts.list` is `list` in the interface `accounts`; `instructions.get`, in the same
/// interface, is `instructions-get`.
fn function_name(interface: &str, api: &str) -> String {
    let words: Vec<String> = api.split('.').map(kebab).collect();
    match words.split_first() {
        Some((noun, rest)) if noun == interface && !rest.is_empty() => rest.join("-"),
        _ => words.join("-"),
    }
}

/// The open ones of `methods` and `events`, and the types they use.
pub fn build(
    repository: &Repository,
    methods: &[Exposed],
    events: &[ExposedEvent],
) -> Result<Api, ApiError> {
    let prose = Prose {
        repository,
        methods,
        events,
    };
    let mut types = Types::new(repository, &prose);

    let mut interfaces: BTreeMap<&'static str, Interface> = BTreeMap::new();
    for entry in methods {
        if let Some(function) = function(entry, &mut types, &prose)? {
            let name = interface(function.scope);
            interfaces
                .entry(name)
                .or_insert_with(|| Interface {
                    name,
                    functions: Vec::new(),
                })
                .functions
                .push(function);
        }
    }
    let events = heard(repository, events, &mut types, &prose)?;

    let interfaces: Vec<Interface> = interfaces.into_values().collect();
    for interface in &interfaces {
        check_names(interface)?;
    }
    let mut types = types.defined();
    unknown::add(&mut types, &interfaces, &events);
    Ok(Api {
        schema: SCHEMA,
        package: PACKAGE,
        interfaces,
        types,
        events,
    })
}

fn function(
    entry: &Exposed,
    types: &mut Types<'_>,
    prose: &Prose<'_>,
) -> Result<Option<Function>, ApiError> {
    let (Exposure::Plugin { scope, access, api }, Some(rate)) =
        (entry.exposure, entry.exposure.rate_group())
    else {
        return Ok(None);
    };
    if entry.stream {
        return Err(ApiError::Stream(entry.method));
    }
    let mut ty = |rust| {
        types.of_method(rust).map_err(|source| ApiError::Method {
            method: entry.method,
            source,
        })
    };
    Ok(Some(Function {
        api,
        wit: function_name(interface(scope), api),
        method: entry.method,
        scope,
        access,
        rate,
        params: ty(entry.params)?,
        result: ty(entry.output)?,
        docs: prose.public(&unindented(entry.docs)),
    }))
}

/// The lines of a `///` as the method table keeps them, without the space each begins with.
fn unindented(docs: &str) -> String {
    let lines: Vec<&str> = docs
        .lines()
        .map(|line| line.strip_prefix(' ').unwrap_or(line))
        .collect();
    lines.join("\n")
}

fn heard(
    repository: &Repository,
    events: &[ExposedEvent],
    types: &mut Types<'_>,
    prose: &Prose<'_>,
) -> Result<Vec<EventDef>, ApiError> {
    let declaration = repository.declarations.get("Event");
    let members = match declaration.map(|declaration| &declaration.ty) {
        Some(Ts::Union(members)) => members.as_slice(),
        _ => &[],
    };
    let payloads: HashMap<&str, Payload<'_>> = members
        .iter()
        .filter_map(member)
        .map(|member| (member.wire, member.payload))
        .collect();

    let mut heard = Vec::new();
    for entry in events {
        let EventExposure::Plugin { scope, api } = entry.exposure else {
            continue;
        };
        let payload =
            match payloads.get(entry.event) {
                Some(Payload::Nothing) => None,
                Some(Payload::Type(ty)) => Some(types.of_event(entry.event, ty).map_err(
                    |source| ApiError::Event {
                        event: entry.event,
                        source,
                    },
                )?),
                Some(Payload::Keys(_)) | None => return Err(ApiError::MissingEvent(entry.event)),
            };
        heard.push(EventDef {
            api,
            event: entry.event,
            scope,
            payload,
            docs: prose.public(repository.sources.case_docs("Event", entry.event)),
        });
    }
    Ok(heard)
}

/// Functions and the types they use share one space of names in WIT.
fn check_names(interface: &Interface) -> Result<(), ApiError> {
    let mut taken: BTreeSet<Cow<'_, str>> = wit::used_types(interface)
        .into_iter()
        .map(|name| wit::local_type(interface, name))
        .collect();
    taken.insert("api-error".into());
    for function in &interface.functions {
        if !is_name(&function.wit) || !taken.insert(function.wit.as_str().into()) {
            return Err(ApiError::FunctionName {
                api: function.api,
                interface: interface.name,
                name: function.wit.clone(),
            });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_function_leaves_out_the_noun_its_interface_is_named_after() {
        for (interface, api, name) in [
            ("accounts", "accounts.list", "list"),
            ("accounts", "hardware.presets", "hardware-presets"),
            ("share-pages", "sharePages.setEnabled", "set-enabled"),
            (
                "browser",
                "browser.localServices.list",
                "local-services-list",
            ),
            ("ssh", "ssh.list", "list"),
            ("ssh", "sshServers.list", "ssh-servers-list"),
        ] {
            assert_eq!(function_name(interface, api), name);
        }
    }
}
