//! `org.freedesktop.impl.portal.FileChooser` at `/org/freedesktop/portal/desktop`.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Instant;

use cm_desktop_wire::MAX_PATH_BYTES;
use futures::channel::oneshot;
use zbus::object_server::ObjectServer;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Signature, Value};
use zbus::{Connection, interface};

use super::request::Request;
use super::{Event, Events, Results, forward};
use crate::chooser::floor::{self, Outcome, RESPONSE_ENDED, RESPONSE_SUCCESS};
use crate::chooser::options::{self, OptionValue};
use crate::chooser::uri;

/// Calls answered at once; more wait for the floor and are refused.
const MAX_IN_FLIGHT: usize = 8;

pub(super) struct FileChooser {
    events: Events,
    serves_folders: bool,
    in_flight: Arc<AtomicUsize>,
}

/// One call, as it arrived.
pub(super) struct Call {
    pub(super) handle: OwnedObjectPath,
    pub(super) app_id: String,
    pub(super) parent_window: String,
    pub(super) title: String,
    pub(super) options: Results,
    arrived: Instant,
}

/// A call in flight; frees its place when dropped.
struct Slot(Arc<AtomicUsize>);

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

#[interface(
    name = "org.freedesktop.impl.portal.FileChooser",
    introspection_docs = false
)]
impl FileChooser {
    #[zbus(out_args("response", "results"))]
    #[allow(clippy::too_many_arguments)]
    async fn open_file(
        &self,
        #[zbus(connection)] connection: &Connection,
        #[zbus(object_server)] server: &ObjectServer,
        handle: OwnedObjectPath,
        app_id: String,
        parent_window: String,
        title: String,
        options: Results,
    ) -> (u32, Results) {
        let call = Call::new(handle, app_id, parent_window, title, options);
        if self.serves_folders && options::is_directory(|key| simplify(call.options.get(key))) {
            self.choose_folders(server, call).await
        } else {
            self.forward(connection, server, "OpenFile", call).await
        }
    }

    #[zbus(out_args("response", "results"))]
    #[allow(clippy::too_many_arguments)]
    async fn save_file(
        &self,
        #[zbus(connection)] connection: &Connection,
        #[zbus(object_server)] server: &ObjectServer,
        handle: OwnedObjectPath,
        app_id: String,
        parent_window: String,
        title: String,
        options: Results,
    ) -> (u32, Results) {
        let call = Call::new(handle, app_id, parent_window, title, options);
        self.forward(connection, server, "SaveFile", call).await
    }

    #[zbus(out_args("response", "results"))]
    #[allow(clippy::too_many_arguments)]
    async fn save_files(
        &self,
        #[zbus(connection)] connection: &Connection,
        #[zbus(object_server)] server: &ObjectServer,
        handle: OwnedObjectPath,
        app_id: String,
        parent_window: String,
        title: String,
        options: Results,
    ) -> (u32, Results) {
        let call = Call::new(handle, app_id, parent_window, title, options);
        self.forward(connection, server, "SaveFiles", call).await
    }
}

impl FileChooser {
    pub(super) fn new(events: Events, serves_folders: bool) -> Self {
        Self {
            events,
            serves_folders,
            in_flight: Arc::new(AtomicUsize::new(0)),
        }
    }

    fn take_slot(&self) -> Option<Slot> {
        self.in_flight
            .try_update(Ordering::AcqRel, Ordering::Acquire, |count| {
                (count < MAX_IN_FLIGHT).then_some(count + 1)
            })
            .ok()
            .map(|_| Slot(Arc::clone(&self.in_flight)))
    }

    /// Asks this computer through the Wayland loop. The request object is exported only
    /// after the loop has the call, so a `Close` always reaches it after the call.
    async fn choose_folders(&self, server: &ObjectServer, call: Call) -> (u32, Results) {
        let Some(_slot) = self.take_slot() else {
            return self.refuse(&call, "too many file chooser calls").await;
        };
        let request = options::folder_request(&call.title, |key| simplify(call.options.get(key)));
        let handle = call.handle.as_str().to_owned();
        let (reply, answer) = oneshot::channel();
        let open = Event::Open {
            handle: handle.clone(),
            request,
            reply,
        };
        if self.events.try_send(open).is_err() {
            return self
                .refuse(&call, "the session is not taking requests")
                .await;
        }
        let exported = server
            .at(
                &call.handle,
                Request::folders(self.events.clone(), handle.clone()),
            )
            .await;
        if !matches!(exported, Ok(true)) {
            let _ = self.events.try_send(Event::Close { handle });
            return self.refuse(&call, "the request object is taken").await;
        }
        let outcome = answer.await.unwrap_or(Outcome::Ended);
        let _ = server.remove::<Request, _>(&call.handle).await;
        self.hold(outcome.is_cancel(), call.arrived).await;
        answer_of(outcome)
    }

    /// Hands the call to GTK's portal unchanged and relays its answer; a `Close` meanwhile
    /// goes to GTK's request object at the same path.
    async fn forward(
        &self,
        connection: &Connection,
        server: &ObjectServer,
        method: &'static str,
        call: Call,
    ) -> (u32, Results) {
        let Some(_slot) = self.take_slot() else {
            return self.refuse(&call, "too many file chooser calls").await;
        };
        let closed = Arc::new(AtomicBool::new(false));
        let is_exported = server
            .at(
                &call.handle,
                Request::forwarded(call.handle.clone(), Arc::clone(&closed)),
            )
            .await
            .unwrap_or(false);
        let answer = forward::call(connection, method, &call).await;
        if is_exported {
            let _ = server.remove::<Request, _>(&call.handle).await;
        }
        let (response, results) = answer.unwrap_or_else(|error| {
            eprintln!(
                "cm-desktop-display: GTK's file chooser did not answer: {}",
                super::reason(&error)
            );
            (RESPONSE_ENDED, Results::new())
        });
        let is_cancel = response != RESPONSE_SUCCESS && !closed.load(Ordering::Acquire);
        self.hold(is_cancel, call.arrived).await;
        (response, results)
    }

    async fn refuse(&self, call: &Call, why: &str) -> (u32, Results) {
        eprintln!("cm-desktop-display: refusing a file chooser call: {why}");
        self.hold(true, call.arrived).await;
        (RESPONSE_ENDED, Results::new())
    }

    /// Waits out the floor on the Wayland loop's clock. Without the loop (the session is
    /// ending) the answer goes at once.
    async fn hold(&self, is_cancel: bool, arrived: Instant) {
        let wait = floor::hold(is_cancel, arrived, Instant::now());
        if wait.is_zero() {
            return;
        }
        let (wake, woken) = oneshot::channel();
        let at = Instant::now() + wait;
        if self.events.try_send(Event::Hold { at, wake }).is_ok() {
            let _ = woken.await;
        }
    }
}

impl Call {
    fn new(
        handle: OwnedObjectPath,
        app_id: String,
        parent_window: String,
        title: String,
        options: Results,
    ) -> Self {
        Self {
            handle,
            app_id,
            parent_window,
            title,
            options,
            arrived: Instant::now(),
        }
    }
}

/// The portal's answer: chosen folders as `file://` URIs.
fn answer_of(outcome: Outcome) -> (u32, Results) {
    let response = outcome.response();
    let mut results = Results::new();
    if let Outcome::Chosen(folders) = outcome {
        let uris: Vec<String> = folders.iter().map(|folder| uri::file_uri(folder)).collect();
        match OwnedValue::try_from(Value::from(uris)) {
            Ok(value) => {
                results.insert("uris".to_owned(), value);
            }
            Err(_) => return (RESPONSE_ENDED, Results::new()),
        }
    }
    (response, results)
}

fn simplify(value: Option<&OwnedValue>) -> OptionValue {
    match value.map(|value| &**value) {
        Some(Value::Bool(flag)) => OptionValue::Flag(*flag),
        Some(Value::Str(text)) => OptionValue::Text(text.as_str().to_owned()),
        Some(Value::Array(array))
            if *array.element_signature() == Signature::U8 && array.len() <= MAX_PATH_BYTES + 1 =>
        {
            array
                .inner()
                .iter()
                .map(|byte| match byte {
                    Value::U8(byte) => Some(*byte),
                    _ => None,
                })
                .collect::<Option<Vec<u8>>>()
                .map_or(OptionValue::Other, OptionValue::Bytes)
        }
        _ => OptionValue::Other,
    }
}
