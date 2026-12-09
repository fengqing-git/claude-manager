use std::fmt;
use std::time::Instant;

use cm_chat_proto::{Capability, ChatEventBatch, ChatRef};

use super::accounts::{AccountsEvent, WatchAccounts};
use super::capability::PhoneCapabilities;
use super::chat::{PanelChanges, WatchChatPanel};
use super::codec::EncodeError;
use super::computer::{PhoneFeature, WatchComputer};
use super::crew::{CrewChange, CrewTaskEvents, WatchCrew};
use super::error::ApiError;
use super::event::{ApiEvent, ComputerEvent, SessionEvent};
use super::followed::{Followed, Observed, Resync};
use super::list::{ListChanges, WatchList};
use super::method::{ApiRequest, ApiResponse, Call, Method};
use super::terminal::TerminalEvent;
use crate::channel::{Event, Message, RequestId, Response};
use crate::rpc::Requests;

/// The phone's side of the contract over [`Requests`]: typed calls, typed answers, and the
/// streams they open, kept in order and started over when events go missing. One per session;
/// [`PhoneClient::new_session`] starts the next.
pub struct PhoneClient<T> {
    requests: Requests<Pending<T>>,
    followed: Followed,
    computer: Option<Described>,
}

struct Described {
    methods: Vec<String>,
    capabilities: PhoneCapabilities,
    chat: Vec<Capability>,
    features: Vec<PhoneFeature>,
}

struct Pending<T> {
    method: Method,
    /// The conversation a `chat.open` or `chat.close` is about, and the epoch asked for.
    chat: Option<(ChatRef, Option<String>)>,
    /// The task a `crew.followTask` or `crew.unfollowTask` is about.
    task: Option<String>,
    /// What a `list.watch` asked to follow.
    list: Option<WatchList>,
    /// What a `chat.watchPanel` asked to follow.
    panel: Option<WatchChatPanel>,
    /// The terminal a `chatTerminal.close` or `chatTerminal.resync` is about.
    terminal: Option<String>,
    origin: Origin<T>,
}

enum Origin<T> {
    Caller(T),
    Resync,
}

#[derive(Debug)]
pub enum Reply<T> {
    Answer {
        context: T,
        result: Result<ApiResponse, CallError>,
    },
    /// The answer to a resync the client sent itself, to apply as that request's answer. After
    /// the computer's stream, read `computer.get` and `chat.list` again; after the accounts',
    /// `accounts.overview`; after the crew's, `crew.overview`; after a task's, `crew.transcript`
    /// with `after`; after the list's, `list.get`; after the panel's, `chat.panel`.
    Resynced(Result<ApiResponse, CallError>),
}

/// Its `Debug` output names only the stream, but for the session's own events.
pub enum Delivery {
    Session(SessionEvent),
    Computer(ComputerEvent),
    Chat(ChatEventBatch),
    Accounts(AccountsEvent),
    Crew(CrewChange),
    /// Where it starts may be past where the phone stands: `crew.transcript` fills the gap.
    CrewTask(CrewTaskEvents),
    List(ListChanges),
    Panel(PanelChanges),
    /// An event of the terminal `terminal`; after `ended` it says nothing more.
    ChatTerminal {
        terminal: String,
        event: TerminalEvent,
    },
    /// Events went missing: send this; its answer comes back as [`Reply::Resynced`].
    Resync(Message),
    Dropped,
}

/// Its `Debug` output never repeats what an unreadable answer held.
#[derive(thiserror::Error)]
pub enum CallError {
    #[error("the computer refused the request")]
    Refused(#[source] ApiError),
    #[error("the computer's answer could not be read")]
    Unreadable(#[source] serde_json::Error),
}

impl fmt::Debug for Delivery {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Session(event) => formatter.debug_tuple("Session").field(event).finish(),
            Self::Computer(_) => formatter.write_str("Computer(..)"),
            Self::Chat(_) => formatter.write_str("Chat(..)"),
            Self::Accounts(_) => formatter.write_str("Accounts(..)"),
            Self::Crew(_) => formatter.write_str("Crew(..)"),
            Self::CrewTask(_) => formatter.write_str("CrewTask(..)"),
            Self::List(_) => formatter.write_str("List(..)"),
            Self::Panel(_) => formatter.write_str("Panel(..)"),
            Self::ChatTerminal { terminal, event } => formatter
                .debug_struct("ChatTerminal")
                .field("terminal", terminal)
                .field("event", event)
                .finish(),
            Self::Resync(message) => formatter.debug_tuple("Resync").field(message).finish(),
            Self::Dropped => formatter.write_str("Dropped"),
        }
    }
}

impl fmt::Debug for CallError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Refused(error) => formatter.debug_tuple("Refused").field(error).finish(),
            Self::Unreadable(error) => formatter
                .debug_struct("Unreadable")
                .field("category", &error.classify())
                .finish_non_exhaustive(),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ClientError {
    #[error("the computer has not been described yet: call computer.get first")]
    NotDescribed,
    #[error("the computer does not serve {}", .0.name())]
    NotServed(Method),
    #[error("the request could not be written")]
    Encode(#[from] EncodeError),
}

impl<T> Default for PhoneClient<T> {
    fn default() -> Self {
        Self {
            requests: Requests::new(),
            followed: Followed::new(),
            computer: None,
        }
    }
}

impl<T> PhoneClient<T> {
    pub fn new() -> Self {
        Self::default()
    }

    /// Sends a request, unless the computer does not list its method. Until `computer.get`
    /// has answered, nothing else may go.
    pub fn call<R: Call>(
        &mut self,
        request: R,
        deadline: Instant,
        context: T,
    ) -> Result<(RequestId, Message), ClientError> {
        let request = request.into_request();
        let method = request.method();
        if method != Method::GetComputer {
            let described = self.computer.as_ref().ok_or(ClientError::NotDescribed)?;
            if !described.methods.iter().any(|name| name == method.name()) {
                return Err(ClientError::NotServed(method));
            }
        }
        self.start(request, Origin::Caller(context), deadline)
    }

    /// Matches an answer to its request. One nobody waits for any more returns `None`.
    pub fn on_response(&mut self, response: Response) -> Option<Reply<T>> {
        let (pending, result) = self.requests.complete(response)?;
        let result = match result {
            Ok(body) => ApiResponse::decode(pending.method, &body).map_err(CallError::Unreadable),
            Err(error) => Err(CallError::Refused(ApiError::from_remote(&error))),
        };
        self.apply(&pending, &result);
        Some(match pending.origin {
            Origin::Caller(context) => Reply::Answer { context, result },
            Origin::Resync => Reply::Resynced(result),
        })
    }

    /// Puts an event in order and reads it. A request it returns is a resync the client began.
    pub fn on_event(&mut self, event: &Event, deadline: Instant) -> Delivery {
        match self.followed.observe(event) {
            Observed::Deliver(ApiEvent::Session(event)) => {
                if let (SessionEvent::CapabilitiesChanged { capabilities }, Some(described)) =
                    (&event, self.computer.as_mut())
                {
                    described.capabilities = capabilities.clone();
                }
                Delivery::Session(event)
            }
            Observed::Deliver(ApiEvent::Computer(event)) => Delivery::Computer(event),
            Observed::Deliver(ApiEvent::Chat(batch)) => Delivery::Chat(batch),
            Observed::Deliver(ApiEvent::Accounts(event)) => Delivery::Accounts(event),
            Observed::Deliver(ApiEvent::Crew(change)) => Delivery::Crew(change),
            Observed::Deliver(ApiEvent::CrewTask(batch)) => Delivery::CrewTask(batch),
            Observed::Deliver(ApiEvent::List(changes)) => Delivery::List(changes),
            Observed::Deliver(ApiEvent::Panel(changes)) => Delivery::Panel(changes),
            // A terminal's events come with the terminal they are of.
            Observed::Deliver(ApiEvent::ChatTerminal(_)) => Delivery::Dropped,
            Observed::Terminal { terminal, event } => Delivery::ChatTerminal { terminal, event },
            Observed::Resync(resync) => {
                let request = match resync {
                    Resync::Computer => ApiRequest::WatchComputer(WatchComputer {}),
                    Resync::Chat(open) => ApiRequest::OpenChat(open),
                    Resync::Accounts => ApiRequest::WatchAccounts(WatchAccounts {}),
                    Resync::Crew => ApiRequest::WatchCrew(WatchCrew {}),
                    Resync::CrewTask(follow) => ApiRequest::FollowCrewTask(follow),
                    Resync::List(watch) => ApiRequest::WatchList(watch),
                    Resync::Panel(watch) => ApiRequest::WatchPanel(watch),
                    Resync::Terminal(resync) => ApiRequest::ResyncChatTerminal(resync),
                };
                match self.start(request, Origin::Resync, deadline) {
                    Ok((_, message)) => Delivery::Resync(message),
                    Err(_) => Delivery::Dropped,
                }
            }
            Observed::Drop => Delivery::Dropped,
        }
    }

    /// What the computer lets this phone do, as it last said.
    pub fn capabilities(&self) -> Option<&PhoneCapabilities> {
        self.computer
            .as_ref()
            .map(|described| &described.capabilities)
    }

    pub fn serves(&self, method: Method) -> bool {
        self.computer
            .as_ref()
            .is_some_and(|described| described.methods.iter().any(|name| name == method.name()))
    }

    /// Whether the computer gave this phone a capability of the chat contract's in
    /// `computer.get`: only then does the phone send what needs it.
    pub fn is_given(&self, capability: Capability) -> bool {
        capability != Capability::Unknown
            && self
                .computer
                .as_ref()
                .is_some_and(|described| described.chat.contains(&capability))
    }

    /// Whether the computer gave this phone a feature it asked for in `computer.get`.
    pub fn has(&self, feature: PhoneFeature) -> bool {
        feature != PhoneFeature::Unknown
            && self
                .computer
                .as_ref()
                .is_some_and(|described| described.features.contains(&feature))
    }

    /// Stops waiting for a request; send the message so the computer stops too. The context is
    /// `None` for a resync.
    pub fn cancel(&mut self, id: RequestId) -> Option<(Option<T>, Message)> {
        let (pending, message) = self.requests.cancel(id)?;
        Some((pending.origin.into_context(), message))
    }

    /// The requests whose deadline passed, with their contexts (`None` for a resync).
    pub fn expire(&mut self, now: Instant) -> Vec<(RequestId, Option<T>)> {
        self.requests
            .expire(now)
            .into_iter()
            .map(|(id, pending)| (id, pending.origin.into_context()))
            .collect()
    }

    pub fn next_deadline(&self) -> Option<Instant> {
        self.requests.next_deadline()
    }

    /// For a new session: gives up every request, forgets the streams and the description.
    /// Request ids keep counting up.
    pub fn new_session(&mut self) -> Vec<(RequestId, T)> {
        self.followed = Followed::new();
        self.computer = None;
        self.requests
            .abandon_all()
            .into_iter()
            .filter_map(|(id, pending)| pending.origin.into_context().map(|context| (id, context)))
            .collect()
    }

    fn start(
        &mut self,
        request: ApiRequest,
        origin: Origin<T>,
        deadline: Instant,
    ) -> Result<(RequestId, Message), ClientError> {
        let body = request.encode()?;
        let method = request.method();
        let (mut chat, mut task, mut list, mut panel, mut terminal) =
            (None, None, None, None, None);
        match request {
            ApiRequest::OpenChat(open) => chat = Some((open.chat, open.epoch)),
            ApiRequest::CloseChat(close) => chat = Some((close.chat, None)),
            ApiRequest::FollowCrewTask(follow) => task = Some(follow.task),
            ApiRequest::UnfollowCrewTask(unfollow) => task = Some(unfollow.task),
            ApiRequest::WatchList(watch) => list = Some(watch),
            ApiRequest::WatchPanel(watch) => panel = Some(watch),
            ApiRequest::CloseChatTerminal(close) => terminal = Some(close.terminal),
            ApiRequest::ResyncChatTerminal(resync) => terminal = Some(resync.terminal),
            _ => {}
        }
        let pending = Pending {
            method,
            chat,
            task,
            list,
            panel,
            terminal,
            origin,
        };
        Ok(self.requests.start(method.name(), body, deadline, pending))
    }

    fn apply(&mut self, pending: &Pending<T>, result: &Result<ApiResponse, CallError>) {
        self.apply_terminal(pending, result);
        if let Some(task) = &pending.task {
            match result {
                Ok(ApiResponse::FollowCrewTask(following)) => {
                    self.followed.follow_task(task.clone(), following);
                }
                Ok(ApiResponse::UnfollowCrewTask(_)) => self.followed.unfollow_task(task),
                // One that cannot be followed again no longer is.
                Err(_) if matches!(pending.origin, Origin::Resync) => {
                    self.followed.unfollow_task(task);
                }
                _ => {}
            }
        }
        match (result, &pending.chat) {
            (Ok(ApiResponse::GetComputer(info)), _) => {
                self.computer = Some(Described {
                    methods: info.methods.clone(),
                    capabilities: info.capabilities.clone(),
                    chat: info.chat.capabilities.clone(),
                    features: info.features.clone(),
                });
            }
            (Ok(ApiResponse::WatchComputer(watching)), _) => {
                self.followed.follow_computer(watching);
            }
            (Ok(ApiResponse::WatchAccounts(watching)), _) => {
                self.followed.follow_accounts(watching);
            }
            (Ok(ApiResponse::UnwatchAccounts(_)), _) => self.followed.unfollow_accounts(),
            (Ok(ApiResponse::WatchCrew(watching)), _) => self.followed.follow_crew(watching),
            (Ok(ApiResponse::UnwatchCrew(_)), _) => self.followed.unfollow_crew(),
            (Ok(ApiResponse::WatchList(watching)), _) => {
                if let Some(watch) = &pending.list {
                    self.followed.follow_list(watch.clone(), watching);
                }
            }
            (Ok(ApiResponse::UnwatchList(_)), _) => self.followed.unfollow_list(),
            (Ok(ApiResponse::WatchPanel(watching)), _) => {
                if let Some(watch) = &pending.panel {
                    self.followed.follow_panel(watch.clone(), watching);
                }
            }
            (Ok(ApiResponse::UnwatchPanel(_)), _) => self.followed.unfollow_panel(),
            // A panel that cannot be followed again no longer is.
            (Err(_), _) if pending.panel.is_some() && matches!(pending.origin, Origin::Resync) => {
                self.followed.unfollow_panel();
            }
            (Ok(ApiResponse::OpenChat(watch)), Some((chat, epoch))) => {
                self.followed
                    .follow_chat(chat.clone(), epoch.clone(), watch);
            }
            (Ok(ApiResponse::CloseChat(_)), Some((chat, _))) => self.followed.unfollow_chat(chat),
            // A conversation that cannot be opened again is no longer followed.
            (Err(_), Some((chat, _))) if matches!(pending.origin, Origin::Resync) => {
                self.followed.unfollow_chat(chat);
            }
            _ => {}
        }
    }
}

impl<T> PhoneClient<T> {
    fn apply_terminal(&mut self, pending: &Pending<T>, result: &Result<ApiResponse, CallError>) {
        match (result, &pending.terminal) {
            (Ok(ApiResponse::OpenChatTerminal(opened)), _) => {
                self.followed.follow_terminal(
                    opened.terminal.clone(),
                    opened.subscription_id(),
                    opened.sequence,
                );
            }
            (Ok(ApiResponse::ResyncChatTerminal(watching)), Some(terminal)) => {
                self.followed.follow_terminal(
                    terminal.clone(),
                    watching.subscription_id(),
                    watching.sequence,
                );
            }
            (Ok(ApiResponse::CloseChatTerminal(_)), Some(terminal)) => {
                self.followed.unfollow_terminal(terminal);
            }
            // A terminal that cannot be followed again no longer is.
            (Err(_), Some(terminal))
                if pending.method == Method::ResyncChatTerminal
                    && matches!(pending.origin, Origin::Resync) =>
            {
                self.followed.unfollow_terminal(terminal);
            }
            _ => {}
        }
    }
}

impl<T> Origin<T> {
    fn into_context(self) -> Option<T> {
        match self {
            Self::Caller(context) => Some(context),
            Self::Resync => None,
        }
    }
}

#[cfg(test)]
#[path = "client_tests.rs"]
mod tests;
