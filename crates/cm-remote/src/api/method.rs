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
use super::capability::{PhoneCapability, SEND, SEND_AND_ANSWER_WITH_FULL_ACCESS, START_STOP};
use super::codec::{self, DecodeError, EncodeError, PhoneRequest};
use super::command::PhoneCommand;
use super::computer::{Account, ComputerInfo, GetComputer, StartAccount, WatchComputer};
use super::conversation::{
    ChatResumed, ChatWatch, Done, FolderList, Forget, ListFolders, ResumeConversation,
    StartConversation, Visible,
};
use super::crew::{
    AddCrewMember, AnswerCrewTask, ApplyCrewLineup, BeginCrewImage, CloseCrewTask,
    CreateCrewProject, CrewChoices, CrewChoicesQuery, CrewFolders, CrewFollowing, CrewGoal,
    CrewGoalPage, CrewGoalsQuery, CrewHandbook, CrewHostUsage, CrewImageAdded, CrewLineup,
    CrewLineups, CrewLineupsQuery, CrewMemberImageQuery, CrewMerges, CrewOverview, CrewPause,
    CrewProject, CrewSent, CrewTask, CrewTaskDetail, CrewTaskPage, CrewTaskTextQuery,
    CrewTasksQuery, CrewTranscript, CrewTranscriptQuery, CrewWorker, DeleteCrewProject,
    DismissCrewLineup, EndCrewRest, FinishCrewImage, FollowCrewTask, GetCrewGoal, GetCrewHandbook,
    GetCrewHostUsage, GetCrewOverview, GetCrewTask, GiveCrewFolder, HoldCrewMember, LandCrewGoal,
    ListCrewFolders, MergeCrewTasks, MoveCrewMember, MoveCrewTask, OpenCrewGoal, PauseCrew,
    RemoveCrewMember, ResumeCrew, SendCrewGoal, SendCrewTask, SetCrewHandbook, SetCrewMemberImage,
    StartCrewGoal, StopCrewGoal, StopCrewTask, UnfollowCrewTask, UnwatchCrew, UpdateCrewGoal,
    UpdateCrewMember, UpdateCrewProject, WatchCrew,
};
use super::event::Watching;
use super::list::{
    AccountList, ChatDeleted, DeleteChat, GetList, ListPath, ListPathQuery, ListRows,
    ListRowsQuery, MoveProject, PinChat, RenameChat, ResetProjectOrder, StartInProject,
    UnwatchList, WatchList,
};
use super::needs::{action_capabilities, mode_capabilities};
use super::notification::NotificationPrefs;
use super::options::{AccountOptions, AccountOptionsQuery};
use super::rate::RateClass;
use super::upload::{BeginImage, CancelImage, FinishImage, ImagePart, ImageUpload, PartReceived};
use crate::channel::Body;

const ANYONE: &[PhoneCapability] = &[];
const VIEW: &[PhoneCapability] = &[PhoneCapability::View];
/// What makes 監工 or a member move, or changes a project: 監工 works with full access, so it is
/// what sending a message into a conversation in `bypass` needs.
const COMMAND_CREW: &[PhoneCapability] = SEND_AND_ANSWER_WITH_FULL_ACCESS;
/// Deleting a conversation cannot be undone, and ends it in the account's Linux when the person
/// agrees: as much as the phone may ever do.
const DELETE_CHAT: &[PhoneCapability] = SEND_AND_ANSWER_WITH_FULL_ACCESS;

const REQUEST: &[RateClass] = &[RateClass::Request];
const UNCOUNTED: &[RateClass] = &[];
const START_CHAT: &[RateClass] = &[RateClass::Request, RateClass::StartChat];
const ADD_IMAGE: &[RateClass] = &[RateClass::Request, RateClass::AddImage];
const START_ACCOUNT: &[RateClass] = &[RateClass::Request, RateClass::StartAccount];
const SEND_MESSAGE: &[RateClass] = &[RateClass::Send];
const SPEAK: &[RateClass] = &[RateClass::Request, RateClass::Send];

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
    /// All of 協作 at a glance, in pages.
    CrewOverview = "crew.overview": GetCrewOverview => CrewOverview, needs VIEW, counts REQUEST;
    /// Follow the overview.
    WatchCrew = "crew.watch": WatchCrew => Watching, needs VIEW, counts REQUEST;
    UnwatchCrew = "crew.unwatch": UnwatchCrew => Done, needs ANYONE, counts REQUEST;
    CrewGoals = "crew.goals": CrewGoalsQuery => CrewGoalPage, needs VIEW, counts REQUEST;
    CrewGoal = "crew.goal": GetCrewGoal => CrewGoal, needs VIEW, counts REQUEST;
    CrewTasks = "crew.tasks": CrewTasksQuery => CrewTaskPage, needs VIEW, counts REQUEST;
    CrewTaskDetail = "crew.taskDetail": GetCrewTask => CrewTaskDetail, needs VIEW,
        counts REQUEST;
    /// A page of one of a task's long texts.
    CrewTaskText = "crew.taskText": CrewTaskTextQuery => ItemTextPage, needs VIEW,
        counts REQUEST;
    /// What an agent on the computer did and said on a task.
    CrewTranscript = "crew.transcript": CrewTranscriptQuery => CrewTranscript, needs VIEW,
        counts REQUEST;
    /// Follow that transcript.
    FollowCrewTask = "crew.followTask": FollowCrewTask => CrewFollowing, needs VIEW,
        counts REQUEST;
    UnfollowCrewTask = "crew.unfollowTask": UnfollowCrewTask => Done, needs ANYONE,
        counts REQUEST;
    CrewHandbook = "crew.handbook": GetCrewHandbook => CrewHandbook, needs VIEW, counts REQUEST;
    CrewMemberImage = "crew.memberImage": CrewMemberImageQuery => AccountAvatar, needs VIEW,
        counts REQUEST;
    CrewHostUsage = "crew.hostUsage": GetCrewHostUsage => CrewHostUsage, needs VIEW,
        counts REQUEST;
    CrewLineups = "crew.lineups": CrewLineupsQuery => CrewLineups, needs VIEW, counts REQUEST;
    /// The folders a project may have, as `folder.list` for a conversation.
    CrewFolders = "crew.folders": ListCrewFolders => CrewFolders, needs SEND, counts REQUEST;
    /// What a card of one worker may choose, as `account.options` for a conversation.
    CrewChoices = "crew.memberChoices": CrewChoicesQuery => CrewChoices, needs SEND,
        counts REQUEST;
    StopCrewTask = "crew.stopTask": StopCrewTask => CrewTask, needs SEND, counts REQUEST;
    StopCrewGoal = "crew.stopGoal": StopCrewGoal => CrewGoal, needs SEND, counts REQUEST;
    PauseCrew = "crew.pauseAll": PauseCrew => CrewPause, needs SEND, counts REQUEST;
    /// Holding a member; letting it go on needs more.
    HoldCrewMember = "crew.holdMember": HoldCrewMember => CrewProject, needs SEND,
        counts REQUEST;
    ResumeCrew = "crew.resumeAll": ResumeCrew => CrewPause, needs COMMAND_CREW, counts REQUEST;
    StartCrewGoal = "crew.startGoal": StartCrewGoal => CrewGoal, needs COMMAND_CREW,
        counts START_CHAT;
    OpenCrewGoal = "crew.openGoal": OpenCrewGoal => CrewGoal, needs COMMAND_CREW,
        counts REQUEST;
    SendCrewGoal = "crew.sendGoal": SendCrewGoal => CrewGoal, needs COMMAND_CREW, counts SPEAK;
    UpdateCrewGoal = "crew.updateGoal": UpdateCrewGoal => CrewGoal, needs COMMAND_CREW,
        counts REQUEST;
    LandCrewGoal = "crew.landGoal": LandCrewGoal => CrewGoal, needs COMMAND_CREW,
        counts REQUEST;
    SendCrewTask = "crew.send": SendCrewTask => CrewSent, needs COMMAND_CREW, counts SPEAK;
    AnswerCrewTask = "crew.answer": AnswerCrewTask => CrewTask, needs COMMAND_CREW,
        counts SPEAK;
    MoveCrewTask = "crew.moveTask": MoveCrewTask => CrewTask, needs COMMAND_CREW,
        counts REQUEST;
    MergeCrewTasks = "crew.mergeTasks": MergeCrewTasks => CrewMerges, needs COMMAND_CREW,
        counts REQUEST;
    CloseCrewTask = "crew.closeTask": CloseCrewTask => CrewTask, needs COMMAND_CREW,
        counts REQUEST;
    CreateCrewProject = "crew.createProject": CreateCrewProject => CrewProject,
        needs COMMAND_CREW, counts REQUEST;
    UpdateCrewProject = "crew.updateProject": UpdateCrewProject => CrewProject,
        needs COMMAND_CREW, counts REQUEST;
    DeleteCrewProject = "crew.deleteProject": DeleteCrewProject => Done, needs COMMAND_CREW,
        counts REQUEST;
    AddCrewMember = "crew.addMember": AddCrewMember => CrewProject, needs COMMAND_CREW,
        counts REQUEST;
    UpdateCrewMember = "crew.updateMember": UpdateCrewMember => CrewProject, needs COMMAND_CREW,
        counts REQUEST;
    RemoveCrewMember = "crew.removeMember": RemoveCrewMember => CrewProject, needs COMMAND_CREW,
        counts REQUEST;
    MoveCrewMember = "crew.moveMember": MoveCrewMember => CrewProject, needs COMMAND_CREW,
        counts REQUEST;
    SetCrewMemberImage = "crew.setMemberImage": SetCrewMemberImage => CrewProject,
        needs COMMAND_CREW, counts REQUEST;
    SetCrewHandbook = "crew.setHandbook": SetCrewHandbook => CrewHandbook, needs COMMAND_CREW,
        counts REQUEST;
    GiveCrewFolder = "crew.giveFolder": GiveCrewFolder => Done, needs COMMAND_CREW,
        counts REQUEST;
    EndCrewRest = "crew.endRest": EndCrewRest => CrewWorker, needs COMMAND_CREW, counts REQUEST;
    ApplyCrewLineup = "crew.applyLineup": ApplyCrewLineup => CrewLineup, needs COMMAND_CREW,
        counts REQUEST;
    DismissCrewLineup = "crew.dismissLineup": DismissCrewLineup => CrewLineup,
        needs COMMAND_CREW, counts REQUEST;
    /// An image for 協作; its parts go up as any upload's.
    BeginCrewImage = "crew.beginImage": BeginCrewImage => ImageUpload, needs COMMAND_CREW,
        counts ADD_IMAGE;
    FinishCrewImage = "crew.finishImage": FinishCrewImage => CrewImageAdded,
        needs COMMAND_CREW, counts REQUEST;
    /// An account's list as the computer's sidebar shows it, in pages.
    GetList = "list.get": GetList => AccountList, needs VIEW, counts REQUEST;
    /// More top-level conversations of one project.
    ListRows = "list.rows": ListRowsQuery => ListRows, needs VIEW, counts REQUEST;
    /// Follow one account's list.
    WatchList = "list.watch": WatchList => Watching, needs VIEW, counts REQUEST;
    UnwatchList = "list.unwatch": UnwatchList => Done, needs ANYONE, counts REQUEST;
    /// A project's or a conversation's folder, to copy.
    ListPath = "list.path": ListPathQuery => ListPath, needs VIEW, counts REQUEST;
    RenameChat = "list.rename": RenameChat => Done, needs SEND, counts REQUEST;
    PinChat = "list.pin": PinChat => Done, needs SEND, counts REQUEST;
    MoveProject = "list.moveProject": MoveProject => Done, needs SEND, counts REQUEST;
    ResetProjectOrder = "list.resetOrder": ResetProjectOrder => Done, needs SEND,
        counts REQUEST;
    DeleteChat = "list.delete": DeleteChat => ChatDeleted, needs DELETE_CHAT, counts REQUEST;
    /// A new conversation in a project, as `chat.start` in a folder; counts with it.
    StartInProject = "list.start": StartInProject => ChatStarted, needs SEND,
        counts START_CHAT;
}

impl ApiRequest {
    /// What this call needs: its method's, and what its body adds. Every request is named, so
    /// that a new one is decided here.
    pub fn capabilities(&self) -> Vec<PhoneCapability> {
        let added = match self {
            Self::Command(command) => action_capabilities(&command.command.action),
            Self::StartChat(start) => mode_capabilities(start.mode),
            Self::StartInProject(start) => mode_capabilities(start.mode),
            // Showing a conversation keeps its notifications from every phone.
            Self::SetVisible(visible) if !visible.is_nothing() => VIEW,
            // Letting a member go on starts what waits for it.
            Self::HoldCrewMember(hold) if !hold.is_held => COMMAND_CREW,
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
            | Self::CrewOverview(_)
            | Self::WatchCrew(_)
            | Self::UnwatchCrew(_)
            | Self::CrewGoals(_)
            | Self::CrewGoal(_)
            | Self::CrewTasks(_)
            | Self::CrewTaskDetail(_)
            | Self::CrewTaskText(_)
            | Self::CrewTranscript(_)
            | Self::FollowCrewTask(_)
            | Self::UnfollowCrewTask(_)
            | Self::CrewHandbook(_)
            | Self::CrewMemberImage(_)
            | Self::CrewHostUsage(_)
            | Self::CrewLineups(_)
            | Self::CrewFolders(_)
            | Self::CrewChoices(_)
            | Self::StopCrewTask(_)
            | Self::StopCrewGoal(_)
            | Self::PauseCrew(_)
            | Self::HoldCrewMember(_)
            | Self::ResumeCrew(_)
            | Self::StartCrewGoal(_)
            | Self::OpenCrewGoal(_)
            | Self::SendCrewGoal(_)
            | Self::UpdateCrewGoal(_)
            | Self::LandCrewGoal(_)
            | Self::SendCrewTask(_)
            | Self::AnswerCrewTask(_)
            | Self::MoveCrewTask(_)
            | Self::MergeCrewTasks(_)
            | Self::CloseCrewTask(_)
            | Self::CreateCrewProject(_)
            | Self::UpdateCrewProject(_)
            | Self::DeleteCrewProject(_)
            | Self::AddCrewMember(_)
            | Self::UpdateCrewMember(_)
            | Self::RemoveCrewMember(_)
            | Self::MoveCrewMember(_)
            | Self::SetCrewMemberImage(_)
            | Self::SetCrewHandbook(_)
            | Self::GiveCrewFolder(_)
            | Self::EndCrewRest(_)
            | Self::ApplyCrewLineup(_)
            | Self::DismissCrewLineup(_)
            | Self::BeginCrewImage(_)
            | Self::FinishCrewImage(_)
            | Self::GetList(_)
            | Self::ListRows(_)
            | Self::WatchList(_)
            | Self::UnwatchList(_)
            | Self::ListPath(_)
            | Self::RenameChat(_)
            | Self::PinChat(_)
            | Self::MoveProject(_)
            | Self::ResetProjectOrder(_)
            | Self::DeleteChat(_)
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
