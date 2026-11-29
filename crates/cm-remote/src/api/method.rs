//! The one table of methods: each method's name, its request and response, what the phone needs
//! to call it and what the call counts against. Both ends build on it, so they cannot drift.
//!
//! Every request in it is read strictly on the computer but `computer.get`'s; every response is
//! read leniently on the phone.

use std::fmt;

use cm_chat_proto::{
    ChatCommandResult, ChatImageAdded, ChatImageChunk, ChatImageQuery, ChatItemsPage,
    ChatItemsQuery, ChatListPage, ChatListQuery, ChatStarted, CloseChat, ItemTextPage,
    ItemTextQuery, MarkChatSeen, OpenChat,
};

use super::accounts::{
    AccountDetail, AccountStop, AccountsOverview, GetAccountDetail, GetOverview, StopAccount,
    UnwatchAccounts, WatchAccounts,
};
use super::avatar::{AccountAvatar, AccountAvatarQuery};
use super::capability::{PhoneCapability, SEND, START_STOP};
use super::codec::{self, DecodeError, EncodeError, PhoneRequest};
use super::command::PhoneCommand;
use super::computer::{Account, ComputerInfo, GetComputer, StartAccount, WatchComputer};
use super::conversation::{
    ChatResumed, ChatWatch, Done, FolderList, Forget, ListFolders, ResumeConversation,
    StartConversation, Visible,
};
use super::event::Watching;
use super::needs::{action_capabilities, mode_capabilities};
use super::notification::NotificationPrefs;
use super::options::{AccountOptions, AccountOptionsQuery};
use super::rate::RateClass;
use super::upload::{BeginImage, CancelImage, FinishImage, ImagePart, ImageUpload, PartReceived};
use crate::channel::Body;

const ANYONE: &[PhoneCapability] = &[];
const VIEW: &[PhoneCapability] = &[PhoneCapability::View];

const REQUEST: &[RateClass] = &[RateClass::Request];
const UNCOUNTED: &[RateClass] = &[];
const START_CHAT: &[RateClass] = &[RateClass::Request, RateClass::StartChat];
const ADD_IMAGE: &[RateClass] = &[RateClass::Request, RateClass::AddImage];
const START_ACCOUNT: &[RateClass] = &[RateClass::Request, RateClass::StartAccount];
const SEND_MESSAGE: &[RateClass] = &[RateClass::Send];

/// A request type and the method it is the body of.
pub trait Call: Sized {
    const METHOD: Method;
    type Response;
    fn into_request(self) -> ApiRequest;
    fn from_response(response: ApiResponse) -> Option<Self::Response>;
}

macro_rules! methods {
    ($(
        $(#[doc = $doc:literal])*
        $variant:ident = $name:literal: $request:ty => $response:ty,
            needs $capabilities:expr, counts $rates:expr;
    )*) => {
        /// A method a phone calls on its computer.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum Method {
            $($(#[doc = $doc])* $variant,)*
        }

        impl Method {
            pub const ALL: &[Method] = &[$(Method::$variant,)*];

            pub fn name(self) -> &'static str {
                match self {
                    $(Method::$variant => $name,)*
                }
            }

            pub fn from_name(name: &str) -> Option<Self> {
                match name {
                    $($name => Some(Method::$variant),)*
                    _ => None,
                }
            }

            /// What every call needs, whatever its body; [`ApiRequest::capabilities`] may add.
            pub fn capabilities(self) -> &'static [PhoneCapability] {
                match self {
                    $(Method::$variant => $capabilities,)*
                }
            }

            /// What every call counts against; [`ApiRequest::rate_classes`] may add.
            pub fn rate_classes(self) -> &'static [RateClass] {
                match self {
                    $(Method::$variant => $rates,)*
                }
            }
        }

        /// A request, one variant per [`Method`]. Its `Debug` output names only the method.
        #[derive(Clone, PartialEq, Eq)]
        pub enum ApiRequest {
            $($variant($request),)*
        }

        /// A response, one variant per [`Method`]. Its `Debug` output names only the method.
        #[derive(Clone, PartialEq, Eq)]
        pub enum ApiResponse {
            $($variant($response),)*
        }

        impl fmt::Debug for ApiRequest {
            fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                match self {
                    $(Self::$variant(_) => {
                        formatter.write_str(concat!("ApiRequest::", stringify!($variant), "(..)"))
                    })*
                }
            }
        }

        impl fmt::Debug for ApiResponse {
            fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                match self {
                    $(Self::$variant(_) => {
                        formatter.write_str(concat!("ApiResponse::", stringify!($variant), "(..)"))
                    })*
                }
            }
        }

        impl ApiRequest {
            pub fn method(&self) -> Method {
                match self {
                    $(Self::$variant(_) => Method::$variant,)*
                }
            }

            pub fn encode(&self) -> Result<Body, EncodeError> {
                match self {
                    $(Self::$variant(request) => codec::encode(request),)*
                }
            }

            /// Reads a phone's request as the computer does: strictly.
            pub fn decode(method: Method, body: &[u8]) -> Result<Self, DecodeError> {
                match method {
                    $(Method::$variant => {
                        <$request as PhoneRequest>::parse(body).map(Self::$variant)
                    })*
                }
            }
        }

        impl ApiResponse {
            pub fn method(&self) -> Method {
                match self {
                    $(Self::$variant(_) => Method::$variant,)*
                }
            }

            pub fn encode(&self) -> Result<Body, EncodeError> {
                match self {
                    $(Self::$variant(response) => codec::encode(response),)*
                }
            }

            /// Reads the computer's answer as the phone does: unknown fields and kinds are
            /// left aside.
            pub fn decode(method: Method, body: &[u8]) -> Result<Self, serde_json::Error> {
                match method {
                    $(Method::$variant => serde_json::from_slice(body).map(Self::$variant),)*
                }
            }
        }

        $(
            impl Call for $request {
                const METHOD: Method = Method::$variant;
                type Response = $response;

                fn into_request(self) -> ApiRequest {
                    ApiRequest::$variant(self)
                }

                fn from_response(response: ApiResponse) -> Option<$response> {
                    match response {
                        ApiResponse::$variant(response) => Some(response),
                        _ => None,
                    }
                }
            }
        )*
    };
}

methods! {
    /// The computer's description. Read leniently: it is how two versions first meet.
    GetComputer = "computer.get": GetComputer => ComputerInfo, needs ANYONE, counts REQUEST;
    /// Follow the computer: its name, its accounts and the open conversations' entries.
    WatchComputer = "computer.watch": WatchComputer => Watching, needs VIEW, counts REQUEST;
    /// Start an account's Linux environment; progress follows on the computer's stream. Needs
    /// the switch to start and stop accounts; a message to a stopped account starts it anyway.
    StartAccount = "account.start": StartAccount => Account, needs START_STOP,
        counts START_ACCOUNT;
    /// The folders a new conversation of an account may start in.
    ListFolders = "folder.list": ListFolders => FolderList, needs SEND, counts REQUEST;
    /// Every open conversation, and a page of the recent ones.
    ListChats = "chat.list": ChatListQuery => ChatListPage, needs VIEW, counts REQUEST;
    /// A conversation's events after `after`, or a snapshot, and the stream of what follows.
    OpenChat = "chat.open": OpenChat => ChatWatch, needs VIEW, counts REQUEST;
    CloseChat = "chat.close": CloseChat => Done, needs ANYONE, counts REQUEST;
    /// History: the page of items before a cursor.
    ChatItems = "chat.items": ChatItemsQuery => ChatItemsPage, needs VIEW, counts REQUEST;
    /// More of an item's text than the item holds.
    ItemText = "chat.itemText": ItemTextQuery => ItemTextPage, needs VIEW, counts REQUEST;
    /// A piece of an image's original.
    ChatImage = "chat.image": ChatImageQuery => ChatImageChunk, needs VIEW, counts REQUEST;
    /// One thing asked of a conversation; what it needs depends on its action.
    Command = "chat.command": PhoneCommand => ChatCommandResult, needs ANYONE, counts REQUEST;
    StartChat = "chat.start": StartConversation => ChatStarted, needs SEND, counts START_CHAT;
    /// An image for a message, in parts.
    BeginImage = "image.begin": BeginImage => ImageUpload, needs SEND, counts ADD_IMAGE;
    ImagePart = "image.part": ImagePart => PartReceived, needs SEND, counts UNCOUNTED;
    FinishImage = "image.finish": FinishImage => ChatImageAdded, needs SEND, counts REQUEST;
    CancelImage = "image.cancel": CancelImage => Done, needs ANYONE, counts REQUEST;
    /// The conversation the phone shows, so that the computer does not notify about it.
    SetVisible = "viewer.visible": Visible => Done, needs ANYONE, counts REQUEST;
    SetNotifications = "push.setPrefs": NotificationPrefs => Done, needs ANYONE, counts REQUEST;
    /// This phone asks the computer to forget it.
    Forget = "phone.forget": Forget => Done, needs ANYONE, counts REQUEST;
    /// The models and modes a new conversation of an account may start with.
    AccountOptions = "account.options": AccountOptionsQuery => AccountOptions,
        needs SEND, counts REQUEST;
    /// The person saw how the conversation stands: it is no longer unseen anywhere, and what
    /// went out about its finished turn is taken down.
    MarkSeen = "chat.seen": MarkChatSeen => Done, needs VIEW, counts REQUEST;
    /// Every account at a glance: its usage, how it runs, what runs in it; and the computer.
    AccountsOverview = "accounts.overview": GetOverview => AccountsOverview,
        needs VIEW, counts REQUEST;
    /// Follow the overview, at most one event an account a second.
    WatchAccounts = "accounts.watch": WatchAccounts => Watching, needs VIEW, counts REQUEST;
    UnwatchAccounts = "accounts.unwatch": UnwatchAccounts => Done, needs ANYONE,
        counts REQUEST;
    /// One account, with what its Linux uses, measured for this request only.
    AccountDetail = "account.detail": GetAccountDetail => AccountDetail,
        needs VIEW, counts REQUEST;
    /// Stop an account once the phone confirmed what it ends. Counts with `account.start`.
    StopAccount = "account.stop": StopAccount => AccountStop, needs START_STOP,
        counts START_ACCOUNT;
    /// An account's picture, small, unless the phone already has its version.
    AccountAvatar = "account.avatar": AccountAvatarQuery => AccountAvatar,
        needs VIEW, counts REQUEST;
    /// Take up again a conversation that runs nowhere, with a message; counts with `chat.start`.
    /// What its mode needs the computer checks, once it knows the mode.
    ResumeChat = "chat.resume": ResumeConversation => ChatResumed, needs SEND,
        counts START_CHAT;
}

impl ApiRequest {
    /// What this call needs: its method's, and what its body adds. Every request is named, so
    /// that a new one is decided here.
    pub fn capabilities(&self) -> Vec<PhoneCapability> {
        let added = match self {
            Self::Command(command) => action_capabilities(&command.command.action),
            Self::StartChat(start) => mode_capabilities(start.mode),
            // Showing a conversation keeps its notifications from every phone.
            Self::SetVisible(visible) if visible.chat.is_some() => VIEW,
            Self::GetComputer(_)
            | Self::WatchComputer(_)
            | Self::StartAccount(_)
            | Self::ListFolders(_)
            | Self::ListChats(_)
            | Self::OpenChat(_)
            | Self::CloseChat(_)
            | Self::ChatItems(_)
            | Self::ItemText(_)
            | Self::ChatImage(_)
            | Self::BeginImage(_)
            | Self::ImagePart(_)
            | Self::FinishImage(_)
            | Self::CancelImage(_)
            | Self::SetVisible(_)
            | Self::SetNotifications(_)
            | Self::Forget(_)
            | Self::AccountOptions(_)
            | Self::MarkSeen(_)
            | Self::AccountsOverview(_)
            | Self::WatchAccounts(_)
            | Self::UnwatchAccounts(_)
            | Self::AccountDetail(_)
            | Self::StopAccount(_)
            | Self::AccountAvatar(_)
            // The mode is the conversation's, which only the computer knows: it checks it
            // with `resume_mode` and starts in `default` where this phone may not.
            | Self::ResumeChat(_) => ANYONE,
        };
        let mut needed = self.method().capabilities().to_vec();
        for capability in added {
            if !needed.contains(capability) {
                needed.push(*capability);
            }
        }
        needed
    }

    /// What this call counts against beyond its method's.
    pub fn rate_classes(&self) -> &'static [RateClass] {
        match self {
            Self::Command(command)
                if matches!(
                    command.command.action,
                    cm_chat_proto::ChatAction::Send { .. }
                ) =>
            {
                SEND_MESSAGE
            }
            _ => UNCOUNTED,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_method_has_one_name_that_leads_back_to_it() {
        for method in Method::ALL {
            assert_eq!(Method::from_name(method.name()), Some(*method));
        }
        let mut names: Vec<&str> = Method::ALL.iter().map(|method| method.name()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), Method::ALL.len());
        assert_eq!(Method::from_name("terminal.attach"), None);
    }

    #[test]
    fn names_fit_the_channels_method_field() {
        for method in Method::ALL {
            let name = method.name();
            assert!(name.len() <= crate::MAX_METHOD_LEN);
            assert!(name.bytes().all(|byte| byte.is_ascii_graphic()));
        }
    }
}
