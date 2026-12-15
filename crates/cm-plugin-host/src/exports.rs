//! The daemon's invokes of the plugin's exports, several at a time: `start` may run for
//! as long as the plugin lives while messages, tools and `stop` come in beside it.

use std::collections::HashMap;
use std::time::Duration;

use cm_plugin_channel::exports::{
    LIFECYCLE_START, LIFECYCLE_STOP, TOOLS_CALL, TOOLS_LIST, UI_MESSAGES_ON_MESSAGE,
};
use cm_plugin_channel::{ExportError, ExportErrorCode, Invoke, LogLevel};
use futures::StreamExt;
use futures::stream::FuturesUnordered;
use serde_json::Value;
use tokio::sync::mpsc;
use wasmtime::component::types::ComponentFunc;
use wasmtime::component::{Accessor, Component, Func, Instance, Type, Val};
use wasmtime::{Engine, Store, Trap};

use crate::Exit;
use crate::api;
use crate::channel::Channel;
use crate::convert::{Mismatch, plain};
use crate::state::State;

/// How long `start` has before the host answers for it and lets it run on.
const START_GRACE: Duration = Duration::from_secs(2);

const KNOWN: &[&str] = &[
    LIFECYCLE_START,
    LIFECYCLE_STOP,
    UI_MESSAGES_ON_MESSAGE,
    TOOLS_LIST,
    TOOLS_CALL,
];

#[derive(Debug, Clone)]
struct Export {
    func: Func,
    ty: ComponentFunc,
}

/// The exports the plugin has, by the names invokes use.
pub(crate) struct Exports(HashMap<&'static str, Export>);

impl Exports {
    pub(crate) fn find(
        store: &mut Store<State>,
        engine: &Engine,
        component: &Component,
        instance: &Instance,
    ) -> Self {
        let interfaces: Vec<(String, String)> = component
            .component_type()
            .exports(engine)
            .filter_map(|(name, _)| {
                api::plugin_interface(name).map(|short| (short.to_owned(), name.to_owned()))
            })
            .collect();
        let mut found = HashMap::new();
        for &export in KNOWN {
            let Some((interface, function)) = export.split_once('.') else {
                continue;
            };
            let Some((_, name)) = interfaces.iter().find(|(short, _)| short == interface) else {
                continue;
            };
            let Some(scope) = instance.get_export_index(&mut *store, None, name) else {
                continue;
            };
            let Some(index) = instance.get_export_index(&mut *store, Some(&scope), function) else {
                continue;
            };
            if let Some(func) = instance.get_func(&mut *store, index) {
                let ty = func.ty(&*store);
                found.insert(export, Export { func, ty });
            }
        }
        Self(found)
    }
}

/// What a call of an export came to: a reply, or the plugin's end.
type Outcome = Result<Result<Value, ExportError>, String>;

impl Export {
    async fn call(&self, accessor: &Accessor<State>, args: &Value) -> Outcome {
        let params = match self.arguments(args) {
            Ok(params) => params,
            Err(mismatch) => {
                return Ok(Err(ExportError::new(
                    ExportErrorCode::Unavailable,
                    format!("this plugin takes other arguments: {mismatch}"),
                )));
            }
        };
        let mut results = vec![Val::Bool(false); self.ty.results().len()];
        match self
            .func
            .call_concurrent(accessor, &params, &mut results)
            .await
        {
            Ok(()) => Ok(self.reply(&results)),
            Err(error) => Err(describe(&error)),
        }
    }

    fn arguments(&self, args: &Value) -> Result<Vec<Val>, Mismatch> {
        self.ty
            .params()
            .map(|(name, ty)| {
                let arg = args.get(plain::camel(name)).unwrap_or(&Value::Null);
                plain::to_val(arg, &ty)
            })
            .collect()
    }

    fn reply(&self, results: &[Val]) -> Result<Value, ExportError> {
        let unreadable = |mismatch: Mismatch| {
            ExportError::new(
                ExportErrorCode::Failed,
                format!("the plugin's answer cannot be read: {mismatch}"),
            )
        };
        let (Some(val), Some(ty)) = (results.first(), self.ty.results().next()) else {
            return Ok(Value::Null);
        };
        match (val, ty) {
            (Val::Result(Ok(None)), _) => Ok(Value::Null),
            (Val::Result(Ok(Some(val))), Type::Result(result)) => match result.ok() {
                Some(ty) => plain::to_json(val, &ty).map_err(unreadable),
                None => Ok(Value::Null),
            },
            (Val::Result(Err(error)), _) => Err(ExportError::new(
                ExportErrorCode::Failed,
                message(error.as_deref()),
            )),
            (val, ty) => plain::to_json(val, &ty).map_err(unreadable),
        }
    }
}

/// The text of an export's error: the `string` of `start`, the `message` of a `tool-error`.
fn message(error: Option<&Val>) -> String {
    match error {
        Some(Val::String(text)) => text.clone(),
        Some(Val::Record(fields)) => fields
            .iter()
            .find_map(|(name, val)| match (name.as_str(), val) {
                ("message", Val::String(text)) => Some(text.clone()),
                _ => None,
            })
            .unwrap_or_else(|| "the plugin failed".into()),
        _ => "the plugin failed".into(),
    }
}

/// Why the plugin stopped, for its log and the daemon.
pub(crate) fn describe(error: &wasmtime::Error) -> String {
    if let Some(Trap::Interrupt) = error.downcast_ref::<Trap>() {
        return "the plugin kept the processor too long without letting go".into();
    }
    if let Some(exit) = error.downcast_ref::<wasmtime_wasi::I32Exit>() {
        return format!("the plugin exited with status {}", exit.0);
    }
    let text = format!("{error:?}");
    crate::channel::truncate_line(&text).to_owned()
}

fn crashed(message: &str) -> ExportError {
    ExportError::new(ExportErrorCode::Crashed, message)
}

/// Serves invokes until the daemon closes the channel or the plugin can no longer go on.
pub(crate) async fn serve(
    accessor: &Accessor<State>,
    exports: &Exports,
    mut invokes: mpsc::UnboundedReceiver<Invoke>,
    channel: &Channel,
) -> Exit {
    let mut running = FuturesUnordered::new();
    loop {
        tokio::select! {
            Some(end) = running.next(), if !running.is_empty() => {
                if let Some(exit) = end {
                    return exit;
                }
            }
            invoke = invokes.recv() => match invoke {
                Some(invoke) => running.push(handle(accessor, exports, channel, invoke)),
                None => return Exit::Done,
            },
        }
    }
}

/// One invoke; `Some` when the plugin cannot go on after it.
async fn handle(
    accessor: &Accessor<State>,
    exports: &Exports,
    channel: &Channel,
    invoke: Invoke,
) -> Option<Exit> {
    let Some(export) = exports.0.get(invoke.export.as_str()) else {
        let error = ExportError::new(
            ExportErrorCode::Unavailable,
            format!("this plugin has no {}", invoke.export),
        );
        channel.reply(invoke.id, Err(error));
        return None;
    };
    let call = export.call(accessor, &invoke.args);
    if invoke.export != LIFECYCLE_START {
        return finish(channel, invoke.id, call.await);
    }
    let mut call = std::pin::pin!(call);
    tokio::select! {
        outcome = &mut call => return finish(channel, invoke.id, outcome),
        () = tokio::time::sleep(START_GRACE) => channel.reply(invoke.id, Ok(Value::Null)),
    }
    // Started, as far as the daemon knows; it fails from now on by ending the process.
    match call.await {
        Ok(Ok(_)) => None,
        Ok(Err(error)) => {
            channel.log(LogLevel::Error, &format!("start failed: {}", error.message));
            Some(Exit::Crashed)
        }
        Err(reason) => finish(channel, invoke.id, Err(reason)),
    }
}

fn finish(channel: &Channel, id: u64, outcome: Outcome) -> Option<Exit> {
    match outcome {
        Ok(reply) => {
            channel.reply(id, reply);
            None
        }
        Err(reason) => {
            channel.log(LogLevel::Error, &format!("the plugin stopped: {reason}"));
            channel.reply(id, Err(crashed(&reason)));
            channel.reply_all(&crashed("the plugin stopped while this was running"));
            Some(Exit::Crashed)
        }
    }
}
