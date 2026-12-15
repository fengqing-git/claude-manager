//! `events.subscribe`: a subscription of the channel as a `stream<event>`. Events of the daemon
//! feed the stream; when the plugin drops it, the host unsubscribes; when the daemon ends the
//! subscription (`lagged`), the stream ends.

use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use cm_plugin_channel::{ApiError, EventMessage};
use tokio::sync::mpsc;
use wasmtime::StoreContextMut;
use wasmtime::component::types::ComponentFunc;
use wasmtime::component::{
    ComponentType, Destination, Lift, LinkerInstance, Lower, StreamProducer, StreamReader,
    StreamResult, Type, Val,
};

use super::Host;
use super::errors::error_val;
use crate::channel::Channel;
use crate::state::State;

/// `events.event`.
#[derive(Debug, Clone, PartialEq, Eq, ComponentType, Lift, Lower)]
#[component(record)]
pub(crate) struct Event {
    name: String,
    account: Option<String>,
    json: String,
}

impl From<EventMessage> for Event {
    fn from(message: EventMessage) -> Self {
        Self {
            name: message.name,
            account: message.account,
            json: message.json,
        }
    }
}

/// Whether the plugin's `subscribe` takes names and returns a stream of [`Event`] as this host
/// makes them.
pub(super) fn fits(ty: &ComponentFunc) -> bool {
    let params: Vec<Type> = ty.params().map(|(_, ty)| ty).collect();
    let [Type::List(names)] = params.as_slice() else {
        return false;
    };
    let Some(Type::Result(result)) = ty.results().next() else {
        return false;
    };
    let Some(Type::Stream(stream)) = result.ok() else {
        return false;
    };
    let Some(Type::Record(event)) = stream.ty() else {
        return false;
    };
    let fields: Vec<(&str, Type)> = event.fields().map(|field| (field.name, field.ty)).collect();
    let is_text = |ty: &Type| matches!(ty, Type::String);
    matches!(names.ty(), Type::String)
        && ty.async_()
        && matches!(
            fields.as_slice(),
            [("name", name), ("account", Type::Option(account)), ("json", json)]
                if is_text(name) && is_text(&account.ty()) && is_text(json)
        )
}

pub(super) fn subscribe(
    instance: &mut LinkerInstance<'_, State>,
    host: &Host,
) -> wasmtime::Result<()> {
    let host = host.clone();
    instance.func_new_concurrent("subscribe", move |accessor, ty, params, results| {
        let host = host.clone();
        Box::pin(async move {
            let names = match params {
                [Val::List(names)] => names
                    .iter()
                    .map(|name| match name {
                        Val::String(name) => Some(name.clone()),
                        _ => None,
                    })
                    .collect::<Option<Vec<String>>>(),
                _ => None,
            };
            let answer = match names {
                Some(names) => host.channel.subscribe(names).await,
                None => Err(ApiError::invalid("event names are text")),
            };
            host.busy.waited();
            let Some(Type::Result(result)) = ty.results().next() else {
                wasmtime::bail!("events.subscribe returns a result");
            };
            results[0] = match answer {
                Ok((subscription, events)) => {
                    let producer = Events {
                        subscription,
                        events,
                        ready: None,
                        channel: Arc::clone(&host.channel),
                    };
                    let stream = accessor.with(|mut access| {
                        StreamReader::new(&mut access, producer)?.try_into_stream_any(&mut access)
                    })?;
                    Val::Result(Ok(Some(Box::new(Val::Stream(stream)))))
                }
                Err(error) => Val::Result(Err(result
                    .err()
                    .map(|ty| error_val(&error, &ty).map(Box::new))
                    .transpose()?)),
            };
            Ok(())
        })
    })
}

/// The write end of one subscription's stream.
struct Events {
    subscription: u64,
    events: mpsc::Receiver<EventMessage>,
    /// An event taken for a read that only asked whether one is there.
    ready: Option<Event>,
    channel: Arc<Channel>,
}

impl<D> StreamProducer<D> for Events {
    type Item = Event;
    type Buffer = Option<Event>;

    fn poll_produce<'a>(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        store: StoreContextMut<'a, D>,
        mut destination: Destination<'a, Event, Option<Event>>,
        finish: bool,
    ) -> Poll<wasmtime::Result<StreamResult>> {
        let this = self.get_mut();
        if this.ready.is_none() {
            match this.events.poll_recv(cx) {
                Poll::Ready(Some(message)) => this.ready = Some(message.into()),
                Poll::Ready(None) => return Poll::Ready(Ok(StreamResult::Dropped)),
                Poll::Pending if finish => return Poll::Ready(Ok(StreamResult::Cancelled)),
                Poll::Pending => return Poll::Pending,
            }
        }
        if destination.remaining(store) != Some(0) {
            destination.set_buffer(this.ready.take());
        }
        Poll::Ready(Ok(StreamResult::Completed))
    }
}

impl Drop for Events {
    fn drop(&mut self) {
        self.channel.unsubscribe(self.subscription);
    }
}
