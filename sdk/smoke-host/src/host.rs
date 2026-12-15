//! The pretend app's side of the plugin's imports: the services the app's plugin host gives (clock,
//! events, log, storage, notify, ui, http), held to the app's own limits, with a clock that only
//! moves when the plugin sleeps.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::task::{Context, Poll};
use std::time::Instant;

use serde_json::Value;
use tokio::sync::{Notify, mpsc, watch};
use wasmtime::component::{
    Accessor, Destination, HasData, Linker, ResourceTable, StreamProducer, StreamReader,
    StreamResult, Val,
};
use wasmtime::{Result, StoreContextMut, StoreLimits, StoreLimitsBuilder};
use wasmtime_wasi::{WasiCtx, WasiCtxView, WasiView};

use crate::convert::Api;
use crate::scenario::{Run, Scenario};

wasmtime::component::bindgen!({
    path: "../rust/claude-manager-plugin/wit",
    inline: "
        package smoke:host;

        world host-side {
            import claude-manager:plugin/clock@1.0.0;
            import claude-manager:plugin/events@1.0.0;
            import claude-manager:plugin/http@1.0.0;
            import claude-manager:plugin/log@1.0.0;
            import claude-manager:plugin/notify@1.0.0;
            import claude-manager:plugin/storage@1.0.0;
            import claude-manager:plugin/ui@1.0.0;
            export claude-manager:plugin/lifecycle@1.0.0;
            export claude-manager:plugin/ui-messages@1.0.0;
        }
    ",
    world: "smoke:host/host-side",
});

use claude_manager::plugin::errors::{ApiError, ErrorCode};
use claude_manager::plugin::{clock, errors, events, http, log, notify, storage, ui};

/// The memory the app gives a regular developer's plugin.
const MEMORY: usize = 256 << 20;

pub struct State {
    wasi: WasiCtx,
    table: ResourceTable,
    pub limits: StoreLimits,
    pub api: Arc<Api>,
    pub scenario: Arc<Scenario>,
    methods: Arc<serde_json::Map<String, Value>>,
    pub granted: BTreeSet<String>,
    pub language: String,
    pub now_ms: u64,
    stop_at_ms: Option<u64>,
    stop_after_notifications: Option<usize>,
    pub stop: Arc<Notify>,
    stop_requested: bool,
    /// Set once the plugin's `stop` has returned: the sleeps the scenario held back end then, as
    /// timers would.
    pub stopped: watch::Sender<bool>,
    /// Sleeps the plugin gave up when it was stopped, rather than waiting them out.
    pub sleeps_cut_short: Arc<AtomicUsize>,
    answered: HashMap<(String, usize), usize>,
    pub calls: BTreeMap<String, usize>,
    /// When the plugin last called anything, in real time.
    pub last_call: Instant,
    pub logs: Vec<(log::Level, String)>,
    pub notifications: Vec<(String, String)>,
    sent_at: Vec<u64>,
    pub storage: BTreeMap<String, String>,
    files: BTreeMap<String, Vec<u8>>,
    pub posts: Vec<(String, Value)>,
    subscriptions: Vec<mpsc::UnboundedSender<events::Event>>,
}

impl State {
    pub fn new(api: Arc<Api>, scenario: Arc<Scenario>, run: &Run) -> Self {
        let wasi = WasiCtx::builder().inherit_stdout().inherit_stderr().build();
        let now_ms = scenario.start_ms;
        Self {
            wasi,
            table: ResourceTable::new(),
            limits: StoreLimitsBuilder::new().memory_size(MEMORY).build(),
            granted: scenario.permissions.iter().cloned().collect(),
            methods: Arc::new(
                scenario
                    .methods
                    .clone()
                    .into_iter()
                    .chain(run.methods.clone())
                    .collect(),
            ),
            api,
            language: run.language.clone(),
            now_ms,
            stop_at_ms: run.stop_after_ms.map(|ms| now_ms + ms),
            stop_after_notifications: run.stop_after_notifications,
            stop: Arc::new(Notify::new()),
            stop_requested: false,
            stopped: watch::Sender::new(false),
            sleeps_cut_short: Arc::new(AtomicUsize::new(0)),
            answered: HashMap::new(),
            calls: BTreeMap::new(),
            last_call: Instant::now(),
            logs: Vec::new(),
            notifications: Vec::new(),
            sent_at: Vec::new(),
            storage: run.storage.clone(),
            files: BTreeMap::new(),
            posts: Vec::new(),
            subscriptions: Vec::new(),
            scenario,
        }
    }

    fn request_stop(&mut self) {
        if !self.stop_requested {
            self.stop_requested = true;
            self.stop.notify_one();
        }
    }

    /// Ends the event streams, as the app does when the plugin has stopped.
    pub fn close_subscriptions(&mut self) {
        self.subscriptions.clear();
    }

    fn count(&mut self, call: &str) {
        *self.calls.entry(call.to_owned()).or_default() += 1;
        self.last_call = Instant::now();
    }

    fn require(&self, scope: &str) -> Result<(), Failure> {
        match self.granted.contains(scope) {
            true => Ok(()),
            false => Err(Failure::new(
                "denied",
                format!("the plugin was not granted {scope}"),
            )),
        }
    }

    /// The scenario's answer to a method of api.json, as the app's JSON; `Err` for a slip in the
    /// scenario, which ends the run.
    pub fn answer(&mut self, function: &Value, params: &Value) -> Result<Result<Value, Failure>> {
        let name = function["api"].as_str().unwrap_or_default().to_owned();
        self.count(&name);
        if let Err(failure) = self.require(function["scope"].as_str().unwrap_or_default()) {
            return Ok(Err(failure));
        }
        let methods = self.methods.clone();
        let Some(matchers) = methods.get(&name).and_then(Value::as_array) else {
            return Ok(Err(Failure::new(
                "unavailable",
                format!("the scenario does not answer {name}"),
            )));
        };
        let Some((index, matcher)) = matchers
            .iter()
            .enumerate()
            .find(|(_, matcher)| contains(params, &matcher["params"]))
        else {
            return Ok(Err(Failure::new(
                "not-found",
                format!("the scenario does not answer {name} {params}"),
            )));
        };
        let answers = matcher["answers"]
            .as_array()
            .filter(|answers| !answers.is_empty());
        let Some(answers) = answers else {
            wasmtime::bail!("{name}: a matcher has no answers")
        };
        let seen = self.answered.entry((name.clone(), index)).or_default();
        let answer = &answers[(*seen).min(answers.len() - 1)];
        *seen += 1;
        if let Some(error) = answer.get("error") {
            return Ok(Err(Failure::from_json(error)?));
        }
        Ok(Ok(match &function["result"] {
            Value::Null => Value::Null,
            ty => self.api.fill(ty, answer.get("ok"))?,
        }))
    }

    fn check_notifications(&mut self) {
        if self
            .stop_after_notifications
            .is_some_and(|n| self.notifications.len() >= n)
        {
            self.request_stop();
        }
    }
}

/// `pattern` is part of `value`: every key it has, `value` has alike.
fn contains(value: &Value, pattern: &Value) -> bool {
    match (value, pattern) {
        (_, Value::Null) => true,
        (Value::Object(value), Value::Object(pattern)) => pattern
            .iter()
            .all(|(key, pattern)| value.get(key).is_some_and(|value| contains(value, pattern))),
        _ => value == pattern,
    }
}

impl WasiView for State {
    fn ctx(&mut self) -> WasiCtxView<'_> {
        WasiCtxView {
            ctx: &mut self.wasi,
            table: &mut self.table,
        }
    }
}

/// An `api-error`.
pub struct Failure {
    code: String,
    message: String,
    app_code: Option<String>,
    params: Vec<(String, String)>,
    retry_after_ms: Option<u64>,
}

impl Failure {
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            app_code: None,
            params: Vec::new(),
            retry_after_ms: None,
        }
    }

    fn with_app_code(mut self, code: &str) -> Self {
        self.app_code = Some(code.into());
        self
    }

    fn from_json(json: &Value) -> Result<Self> {
        let code = json["code"].as_str().unwrap_or("internal");
        let mut failure = Self::new(code, json["message"].as_str().unwrap_or("scripted failure"));
        failure.app_code = json["appCode"].as_str().map(str::to_owned);
        failure.params = json["params"]
            .as_object()
            .map(|params| {
                params
                    .iter()
                    .map(|(key, value)| {
                        (key.clone(), value.as_str().unwrap_or_default().to_owned())
                    })
                    .collect()
            })
            .unwrap_or_default();
        failure.retry_after_ms = json["retryAfterMs"].as_u64();
        error_code(&failure.code)?;
        Ok(failure)
    }

    pub fn to_val(&self) -> Val {
        let text = |text: &str| Val::String(text.to_owned());
        Val::Record(vec![
            ("code".into(), Val::Enum(self.code.clone())),
            ("message".into(), text(&self.message)),
            (
                "app-code".into(),
                Val::Option(self.app_code.as_deref().map(|code| Box::new(text(code)))),
            ),
            (
                "params".into(),
                Val::List(
                    self.params
                        .iter()
                        .map(|(key, value)| Val::Tuple(vec![text(key), text(value)]))
                        .collect(),
                ),
            ),
            (
                "retry-after-ms".into(),
                Val::Option(self.retry_after_ms.map(|ms| Box::new(Val::U64(ms)))),
            ),
        ])
    }

    fn into_api_error(self) -> ApiError {
        ApiError {
            code: error_code(&self.code).unwrap_or(ErrorCode::Internal),
            message: self.message,
            app_code: self.app_code,
            params: self.params,
            retry_after_ms: self.retry_after_ms,
        }
    }
}

fn error_code(code: &str) -> Result<ErrorCode> {
    Ok(match code {
        "denied" => ErrorCode::Denied,
        "not-found" => ErrorCode::NotFound,
        "invalid" => ErrorCode::Invalid,
        "rate-limited" => ErrorCode::RateLimited,
        "unavailable" => ErrorCode::Unavailable,
        "internal" => ErrorCode::Internal,
        other => wasmtime::bail!("no error code {other}"),
    })
}

fn fail<T>(code: &str, message: impl Into<String>) -> Result<T, ApiError> {
    Err(Failure::new(code, message).into_api_error())
}

/// Projects the store's data for the generated traits.
pub struct Plugin;

impl HasData for Plugin {
    type Data<'a> = &'a mut State;
}

pub fn link(linker: &mut Linker<State>) -> Result<()> {
    HostSide::add_to_linker::<State, Plugin>(linker, |state| state)
}

fn with<T, R>(accessor: &Accessor<T, Plugin>, f: impl FnOnce(&mut State) -> R) -> R {
    accessor.with(|mut access| f(access.get()))
}

impl errors::Host for State {}
impl events::Host for State {}
impl http::Host for State {}
impl notify::Host for State {}
impl storage::Host for State {}
impl ui::Host for State {}

impl clock::Host for State {
    fn now(&mut self) -> u64 {
        self.now_ms
    }
}

/// Counts a sleep that is dropped before it ends.
struct CutShort(Option<Arc<AtomicUsize>>);

impl Drop for CutShort {
    fn drop(&mut self) {
        if let Some(count) = self.0.take() {
            count.fetch_add(1, Ordering::Relaxed);
        }
    }
}

impl<T> clock::HostWithStore<T> for Plugin {
    async fn sleep(accessor: &Accessor<T, Self>, ms: u64) {
        let held = with(accessor, |state| {
            state.count("clock.sleep");
            let wake = state.now_ms.saturating_add(ms);
            if state.stop_at_ms.is_some_and(|stop| wake > stop) {
                state.now_ms = state.now_ms.max(state.stop_at_ms.unwrap_or_default());
                state.request_stop();
                Some((state.stopped.subscribe(), state.sleeps_cut_short.clone()))
            } else {
                state.now_ms = wake;
                None
            }
        });
        if let Some((mut stopped, count)) = held {
            // The scenario ends here: the sleep lasts until the plugin has been stopped.
            let mut cut_short = CutShort(Some(count));
            let _ = stopped.wait_for(|stopped| *stopped).await;
            cut_short.0 = None;
        }
        tokio::task::yield_now().await;
    }
}

impl log::Host for State {
    fn write(&mut self, level: log::Level, message: String) {
        self.last_call = Instant::now();
        println!(
            "    log     {:<5} {message}",
            format!("{level:?}").to_lowercase()
        );
        self.logs.push((level, message));
    }
}

impl<T> notify::HostWithStore<T> for Plugin {
    async fn send(
        accessor: &Accessor<T, Self>,
        title: String,
        body: String,
    ) -> Result<(), ApiError> {
        with(accessor, |state| {
            state.count("notify.send");
            state.require("notify").map_err(Failure::into_api_error)?;
            if title.chars().count() > 100 || body.chars().count() > 1000 {
                return fail(
                    "invalid",
                    "a title has at most 100 characters and a body 1000",
                );
            }
            let minute_ago = state.now_ms.saturating_sub(60_000);
            state.sent_at.retain(|&at| at > minute_ago);
            if state.sent_at.len() >= 10 {
                let mut failure = Failure::new("rate-limited", "at most 10 notifications a minute");
                failure.retry_after_ms = Some(state.sent_at[0] + 60_000 - state.now_ms);
                return Err(failure.into_api_error());
            }
            println!("    notify  {title} | {body}");
            state.sent_at.push(state.now_ms);
            state.notifications.push((title, body));
            state.check_notifications();
            Ok(())
        })
    }
}

impl<T> ui::HostWithStore<T> for Plugin {
    async fn open(accessor: &Accessor<T, Self>, page: String) -> Result<(), ApiError> {
        with(accessor, |state| {
            state.count("ui.open");
            state.require("ui").map_err(Failure::into_api_error)?;
            match state.scenario.pages.contains(&page) {
                true => Ok(()),
                false => fail("invalid", format!("the manifest has no page {page}")),
            }
        })
    }

    async fn post_message(
        accessor: &Accessor<T, Self>,
        page: String,
        json: String,
    ) -> Result<(), ApiError> {
        with(accessor, |state| {
            state.count("ui.postMessage");
            state.require("ui").map_err(Failure::into_api_error)?;
            if !state.scenario.pages.contains(&page) {
                return fail("invalid", format!("the manifest has no page {page}"));
            }
            match serde_json::from_str(&json) {
                Ok(value) => {
                    state.posts.push((page, value));
                    Ok(())
                }
                Err(error) => fail("invalid", format!("not JSON: {error}")),
            }
        })
    }

    async fn theme(accessor: &Accessor<T, Self>) -> Result<ui::ColorScheme, ApiError> {
        with(accessor, |state| {
            state.count("ui.theme");
            state.require("ui").map_err(Failure::into_api_error)?;
            Ok(ui::ColorScheme::Light)
        })
    }

    async fn locale(accessor: &Accessor<T, Self>) -> Result<String, ApiError> {
        with(accessor, |state| {
            state.count("ui.locale");
            state.require("ui").map_err(Failure::into_api_error)?;
            Ok(state.language.clone())
        })
    }
}

impl<T> http::HostWithStore<T> for Plugin {
    async fn fetch(
        accessor: &Accessor<T, Self>,
        request: http::Request,
    ) -> Result<http::Response, ApiError> {
        with(accessor, |state| {
            state.count("http.fetch");
            state.require("network").map_err(Failure::into_api_error)?;
            // As in the app: https alone, and only to a host the manifest names, never an IP.
            let Some(rest) = request
                .url
                .get(..8)
                .filter(|scheme| scheme.eq_ignore_ascii_case("https://"))
                .map(|_| &request.url[8..])
            else {
                return Err(Failure::new("denied", "only https")
                    .with_app_code("not_https")
                    .into_api_error());
            };
            let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
            let host = match authority.strip_prefix('[') {
                Some(_) => "",
                None => authority
                    .rsplit_once(':')
                    .map_or(authority, |(host, _)| host),
            };
            let host = host.trim_end_matches('.').to_ascii_lowercase();
            let is_ip = host.is_empty() || host.parse::<std::net::Ipv4Addr>().is_ok();
            if is_ip || !state.scenario.domains.contains(&host) {
                return Err(Failure::new(
                    "denied",
                    format!("{host} is not a host the manifest names"),
                )
                .with_app_code("domain_not_declared")
                .into_api_error());
            }
            Err(
                Failure::new("unavailable", "the smoke host does not reach the network")
                    .with_app_code("connect_failed")
                    .into_api_error(),
            )
        })
    }
}

fn key_fits(key: &str) -> bool {
    (1..=512).contains(&key.len())
}

/// A file's path as the app takes it: at most 255 bytes and 8 parts, each of 1–100 ASCII letters,
/// digits, `.`, `_` and `-`, not starting with `.`.
fn path_fits(path: &str) -> bool {
    let parts: Vec<&str> = path.split('/').collect();
    path.len() <= 255
        && parts.len() <= 8
        && parts.iter().all(|part| {
            (1..=100).contains(&part.chars().count())
                && !part.starts_with('.')
                && part
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        })
}

impl<T> storage::HostWithStore<T> for Plugin {
    async fn get(accessor: &Accessor<T, Self>, key: String) -> Result<Option<String>, ApiError> {
        with(accessor, |state| {
            state.count("storage.get");
            if !key_fits(&key) {
                return fail("invalid", "a key has 1-512 bytes");
            }
            Ok(state.storage.get(&key).cloned())
        })
    }

    async fn set(accessor: &Accessor<T, Self>, key: String, value: String) -> Result<(), ApiError> {
        with(accessor, |state| {
            state.count("storage.set");
            if !key_fits(&key) {
                return fail("invalid", "a key has 1-512 bytes");
            }
            if value.len() > 1 << 20 {
                return Err(Failure::new("invalid", "a value has at most 1 MiB")
                    .with_app_code("too_large")
                    .into_api_error());
            }
            state.storage.insert(key, value);
            Ok(())
        })
    }

    async fn delete(accessor: &Accessor<T, Self>, key: String) -> Result<(), ApiError> {
        with(accessor, |state| {
            state.count("storage.delete");
            if !key_fits(&key) {
                return fail("invalid", "a key has 1-512 bytes");
            }
            state.storage.remove(&key);
            Ok(())
        })
    }

    async fn keys(accessor: &Accessor<T, Self>, prefix: String) -> Result<Vec<String>, ApiError> {
        with(accessor, |state| {
            state.count("storage.keys");
            Ok(state
                .storage
                .keys()
                .filter(|key| key.starts_with(&prefix))
                .cloned()
                .collect())
        })
    }

    async fn read_file(accessor: &Accessor<T, Self>, path: String) -> Result<Vec<u8>, ApiError> {
        with(accessor, |state| {
            state.count("storage.readFile");
            if !path_fits(&path) {
                return fail("invalid", "not a path the app takes");
            }
            match state.files.get(&path) {
                Some(bytes) => Ok(bytes.clone()),
                None => fail("not-found", format!("no file {path}")),
            }
        })
    }

    async fn write_file(
        accessor: &Accessor<T, Self>,
        path: String,
        bytes: Vec<u8>,
    ) -> Result<(), ApiError> {
        with(accessor, |state| {
            state.count("storage.writeFile");
            if !path_fits(&path) {
                return fail("invalid", "not a path the app takes");
            }
            if bytes.len() > 10 << 20 {
                return Err(Failure::new("invalid", "a file has at most 10 MiB")
                    .with_app_code("too_large")
                    .into_api_error());
            }
            state.files.insert(path, bytes);
            Ok(())
        })
    }

    async fn delete_file(accessor: &Accessor<T, Self>, path: String) -> Result<(), ApiError> {
        with(accessor, |state| {
            state.count("storage.deleteFile");
            if !path_fits(&path) {
                return fail("invalid", "not a path the app takes");
            }
            state.files.remove(&path);
            Ok(())
        })
    }

    async fn files(accessor: &Accessor<T, Self>) -> Result<Vec<storage::File>, ApiError> {
        with(accessor, |state| {
            state.count("storage.files");
            Ok(state
                .files
                .iter()
                .map(|(path, bytes)| storage::File {
                    path: path.clone(),
                    size: bytes.len() as u64,
                })
                .collect())
        })
    }
}

impl<T> events::HostWithStore<T> for Plugin {
    async fn subscribe(
        accessor: &Accessor<T, Self>,
        names: Vec<String>,
    ) -> Result<StreamReader<events::Event>, ApiError> {
        let receiver = with(accessor, |state| {
            state.count("events.subscribe");
            if names.is_empty() || names.len() > 64 || state.subscriptions.len() >= 64 {
                return fail("invalid", "1-64 names, and at most 64 subscriptions");
            }
            for name in &names {
                let Some(event) = state.api.event(name) else {
                    return fail("unavailable", format!("no event {name}"));
                };
                if let Err(failure) = state.require(event["scope"].as_str().unwrap_or_default()) {
                    return Err(
                        Failure::new("denied", format!("{name}: {}", failure.message))
                            .into_api_error(),
                    );
                }
            }
            let (sender, receiver) = mpsc::unbounded_channel();
            for event in state
                .scenario
                .events
                .iter()
                .filter(|event| names.contains(&event.name))
            {
                let event = events::Event {
                    name: event.name.clone(),
                    account: event.account.clone(),
                    json: event.json.clone(),
                };
                let _ = sender.send(event);
            }
            state.subscriptions.push(sender);
            Ok(receiver)
        })?;
        Ok(accessor
            .with(|mut access| StreamReader::new(&mut access, Events(receiver)))
            .expect("a stream"))
    }
}

/// The events of one subscription: the scenario's at once, then nothing until the plugin stops.
struct Events(mpsc::UnboundedReceiver<events::Event>);

impl<D> StreamProducer<D> for Events {
    type Item = events::Event;
    type Buffer = Option<events::Event>;

    fn poll_produce<'a>(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        store: StoreContextMut<'a, D>,
        mut destination: Destination<'a, Self::Item, Self::Buffer>,
        finish: bool,
    ) -> Poll<Result<StreamResult>> {
        if destination.remaining(store) == Some(0) {
            return Poll::Ready(Ok(StreamResult::Completed));
        }
        match self.get_mut().0.poll_recv(cx) {
            Poll::Ready(Some(event)) => {
                destination.set_buffer(Some(event));
                Poll::Ready(Ok(StreamResult::Completed))
            }
            Poll::Ready(None) => Poll::Ready(Ok(StreamResult::Dropped)),
            Poll::Pending if finish => Poll::Ready(Ok(StreamResult::Cancelled)),
            Poll::Pending => Poll::Pending,
        }
    }
}
