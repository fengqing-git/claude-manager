use std::time::Instant;

use cm_chat_proto::{
    ChatCommandResult, ChatHello, ChatImageAdded, ChatImageChunk, ChatImageQuery, ChatItemsPage,
    ChatItemsQuery, ChatListPage, ChatListQuery, ChatOpened, ChatRef, ChatStarted, CloseChat,
    ItemTextPage, ItemTextQuery, MarkChatSeen, OpenChat,
};

use super::accounts::{
    AccountDetail, AccountStop, AccountsOverview, GetAccountDetail, StopAccount,
};
use super::avatar::{AccountAvatar, AccountAvatarQuery};
use super::capability::{PhoneCapabilities, PhoneCapability, SEND};
use super::codec::EncodeError;
use super::command::PhoneCommand;
use super::computer::{Account, ComputerInfo, StartAccount};
use super::conversation::{
    ChatResumed, Done, FolderList, ListFolders, ResumeConversation, StartConversation, Visible,
};
use super::crew::{
    BeginCrewImage, CrewImageAdded, CrewImageFor, CrewProject, FollowCrewTask, SetCrewMemberImage,
};
use super::error::ApiError;
use super::event::{PartingReason, SessionEvent};
use super::limits::fit_command_result;
use super::list::WatchList;
use super::method::{ApiRequest, ApiResponse, Method};
use super::notification::NotificationPrefs;
use super::options::{AccountOptions, AccountOptionsQuery};
use super::rate::RateLimits;
use super::streams::Streams;
use super::upload::{BeginImage, UploadedCrewImage, UploadedImage};
use super::uploads::Uploads;
use crate::channel::{Body, Message, RemoteError, Request};

/// What the daemon does for one phone. Each method answers at once; whatever takes longer
/// reports through the streams. The [`Dispatcher`] has read the request strictly and checked the
/// phone's switches and rates before it calls; the daemon still checks what only it knows, such
/// as that a model or a mode is one the conversation offers and that an option is the card's.
pub trait Computer {
    /// `methods` and `capabilities` are the dispatcher's to fill in, and it leaves the accounts
    /// out for a phone that may not view. `chat.viewer` is this phone as the conversations'
    /// other viewers see it: its id and the name it paired with.
    fn describe(&mut self, hello: &ChatHello) -> Result<ComputerInfo, ApiError>;
    fn watch_computer(&mut self) -> Result<(), ApiError>;
    fn start_account(&mut self, request: StartAccount) -> Result<Account, ApiError>;
    fn list_folders(&mut self, request: ListFolders) -> Result<FolderList, ApiError>;
    fn list_chats(&mut self, query: ChatListQuery) -> Result<ChatListPage, ApiError>;
    /// Registers this phone as one of the conversation's viewers. It comes again for an open
    /// conversation after a gap, with `after`: answer as for any other.
    fn open_chat(&mut self, request: OpenChat) -> Result<ChatOpened, ApiError>;
    fn close_chat(&mut self, request: CloseChat) -> Result<(), ApiError>;
    fn chat_items(&mut self, query: ChatItemsQuery) -> Result<ChatItemsPage, ApiError>;
    /// [`limits::item_text_page`](super::limits::item_text_page) cuts the page.
    fn item_text(&mut self, query: ItemTextQuery) -> Result<ItemTextPage, ApiError>;
    /// [`limits::image_chunk`](super::limits::image_chunk) cuts the piece.
    fn chat_image(&mut self, query: ChatImageQuery) -> Result<ChatImageChunk, ApiError>;
    /// Must refuse with [`check_in_mode`](super::check_in_mode) where the conversation carries
    /// the command out, against its mode and this phone's switches at that moment, in the same
    /// step as it carries it out: a phone without full access may not keep Claude going where it
    /// runs commands without asking (`auto`, `bypass`), nor one without the switch to answer
    /// where it changes files without asking (`acceptEdits`). An answer with `seen` lands only
    /// on the card the notification of that digest showed, unchanged since. An `unqueue` back
    /// into the box takes the message out only when
    /// [`limits::withdrawal_fits`](super::limits::withdrawal_fits).
    fn command(&mut self, command: PhoneCommand) -> Result<ChatCommandResult, ApiError>;
    /// `chat.seen`: the person saw the conversation on this phone.
    fn mark_seen(&mut self, request: MarkChatSeen) -> Result<(), ApiError>;
    /// The folder id must be one `list_folders` offered. Must refuse with
    /// [`check_start_mode`](super::check_start_mode) for the mode the conversation would start
    /// in: the one asked for, or the account's own default when none is.
    fn start_chat(&mut self, request: StartConversation) -> Result<ChatStarted, ApiError>;
    /// Before an upload begins, such as to check that the account exists.
    fn begin_image(&mut self, request: &BeginImage) -> Result<(), ApiError>;
    /// A finished upload, to keep for a message.
    fn add_image(&mut self, image: UploadedImage) -> Result<ChatImageAdded, ApiError>;
    fn set_visible(&mut self, request: Visible) -> Result<(), ApiError>;
    fn set_notifications(&mut self, prefs: NotificationPrefs) -> Result<(), ApiError>;
    /// Remove this phone's pairing; then [`Dispatcher::part`] with `removed`.
    fn forget(&mut self) -> Result<(), ApiError>;
    /// What a new conversation of the account may start with. The dispatcher marks each mode
    /// for this phone. A computer that does not say answers with none, and the phone offers
    /// only the defaults.
    fn account_options(
        &mut self,
        request: AccountOptionsQuery,
    ) -> Result<AccountOptions, ApiError> {
        let _ = request;
        Ok(AccountOptions::default())
    }
    /// Every account and the computer. A computer that does not serve the overview leaves it
    /// out of its methods, so a phone never calls it there.
    fn accounts_overview(&mut self) -> Result<AccountsOverview, ApiError> {
        Err(ApiError::unsupported("accounts"))
    }
    /// From now on, the overview's changes go out on the stream the dispatcher opened, at most
    /// one an account a second; nothing is gathered for a phone that does not watch.
    fn watch_accounts(&mut self) -> Result<(), ApiError> {
        Err(ApiError::unsupported("accounts"))
    }
    fn unwatch_accounts(&mut self) {}
    /// Measures what the account's Linux uses now, for this request only.
    fn account_detail(&mut self, request: GetAccountDetail) -> Result<AccountDetail, ApiError> {
        let _ = request;
        Err(ApiError::unsupported("accounts"))
    }
    /// Must check `request.seen` against what a stop would end in the same step as it stops,
    /// so that nothing the phone did not show is ended: answer [`AccountStop::Changed`] and
    /// stop nothing when it differs. Must record the stop.
    fn stop_account(&mut self, request: StopAccount) -> Result<AccountStop, ApiError> {
        let _ = request;
        Err(ApiError::unsupported("accounts"))
    }
    /// `account.avatar`: only an account this phone is shown, its picture made small by the
    /// computer itself. A computer that does not say answers that there is none.
    fn account_avatar(&mut self, request: AccountAvatarQuery) -> Result<AccountAvatar, ApiError> {
        let _ = request;
        Ok(AccountAvatar::none())
    }
    /// `chat.resume`: must start the conversation only under the account it belongs to and in a
    /// folder that account may start in now, as `start_chat` checks; in the mode
    /// [`resume_mode`](super::resume_mode) gives for this phone; never a second `claude` for it.
    /// A computer that does not take conversations up leaves it out of its methods.
    fn resume_chat(&mut self, request: ResumeConversation) -> Result<ChatResumed, ApiError> {
        let _ = request;
        Err(ApiError::unsupported("resume"))
    }
    /// Every request about 協作 but the streams' and the uploads', which have methods of their
    /// own below; the answer is the request's own. Must check what only the computer knows, must
    /// name folders by the ids it gave alone, and must record every action. A computer that does
    /// not serve 協作 leaves its methods out.
    fn crew(&mut self, request: ApiRequest) -> Result<ApiResponse, ApiError> {
        let _ = request;
        Err(ApiError::unsupported("crew"))
    }
    /// From now on 協作's changes go out on the stream the dispatcher opened, as `crew.watch`
    /// says; nothing is gathered for a phone that does not watch.
    fn watch_crew(&mut self) -> Result<(), ApiError> {
        Err(ApiError::unsupported("crew"))
    }
    fn unwatch_crew(&mut self) {}
    /// What the task adds to its transcript from now on goes out on the stream the dispatcher
    /// opened; it comes again after a gap.
    fn follow_task(&mut self, request: &FollowCrewTask) -> Result<(), ApiError> {
        let _ = request;
        Err(ApiError::unsupported("crew"))
    }
    fn unfollow_task(&mut self, task: &str) {
        let _ = task;
    }
    /// Before an upload for 協作 begins, such as to check that its owner exists.
    fn begin_crew_image(&mut self, request: &BeginCrewImage) -> Result<(), ApiError> {
        let _ = request;
        Err(ApiError::unsupported("crew"))
    }
    /// A finished upload, to keep for a message to its owner.
    fn add_crew_image(&mut self, image: UploadedCrewImage) -> Result<CrewImageAdded, ApiError> {
        let _ = image;
        Err(ApiError::unsupported("crew"))
    }
    /// `crew.setMemberImage`, with the picture its upload held.
    fn set_member_image(
        &mut self,
        request: SetCrewMemberImage,
        picture: Option<UploadedCrewImage>,
    ) -> Result<CrewProject, ApiError> {
        let _ = (request, picture);
        Err(ApiError::unsupported("crew"))
    }
    /// Every request about an account's list but its stream's; the answer is the request's own.
    /// Must read and change the list with the computer's own rules and store, must name
    /// projects by the ids it gave alone, must check `list.start`'s mode as `start_chat` does,
    /// and must record every change. A computer that does not serve the list leaves its methods
    /// out.
    fn list(&mut self, request: ApiRequest) -> Result<ApiResponse, ApiError> {
        let _ = request;
        Err(ApiError::unsupported("list"))
    }
    /// From now on the changes of the list `request` names go out on the stream the dispatcher
    /// opened, in place of any other list's; nothing is gathered for a phone that does not
    /// watch.
    fn watch_list(&mut self, request: &WatchList) -> Result<(), ApiError> {
        let _ = request;
        Err(ApiError::unsupported("list"))
    }
    fn unwatch_list(&mut self) {}
}

/// The computer's side of one session: it reads each request, checks it against the phone's
/// switches and rates, calls the [`Computer`] and writes the answer. `image.part` and
/// `image.cancel` it serves itself, and it numbers every stream's events. Put a
/// [`Serving`](crate::Serving) of [`MAX_CONCURRENT_REQUESTS`](super::limits::MAX_CONCURRENT_REQUESTS)
/// in front of it.
#[derive(Debug)]
pub struct Dispatcher {
    capabilities: PhoneCapabilities,
    streams: Streams,
    uploads: Uploads,
}

/// What new switches for the phone stopped.
#[derive(Debug)]
pub struct CapabilitiesApplied {
    /// The session event that tells the phone; send it.
    pub event: Message,
    /// Conversations whose viewer registration to drop, when the phone may no longer view.
    pub closed: Vec<ChatRef>,
}

impl Dispatcher {
    pub fn new(capabilities: PhoneCapabilities) -> Self {
        Self {
            capabilities,
            streams: Streams::new(),
            uploads: Uploads::new(),
        }
    }

    pub fn capabilities(&self) -> &PhoneCapabilities {
        &self.capabilities
    }

    /// Where events for this session are numbered and written.
    pub fn streams(&mut self) -> &mut Streams {
        &mut self.streams
    }

    /// The answer to `request`, for [`Serving::finish`](crate::Serving::finish). `limits` are
    /// the phone's, kept across its sessions.
    pub fn handle<C: Computer>(
        &mut self,
        computer: &mut C,
        limits: &mut RateLimits,
        request: &Request,
        now: Instant,
    ) -> Result<Body, RemoteError> {
        let response = self
            .serve(computer, limits, request, now)
            .map_err(|error| error.to_remote())?;
        response.encode().map_err(|error| {
            match error {
                EncodeError::TooLarge { limit, .. } => ApiError::too_large("response", limit),
                EncodeError::Json(_) => ApiError::Internal,
            }
            .to_remote()
        })
    }

    fn serve<C: Computer>(
        &mut self,
        computer: &mut C,
        limits: &mut RateLimits,
        request: &Request,
        now: Instant,
    ) -> Result<ApiResponse, ApiError> {
        let method = Method::from_name(&request.method).ok_or_else(|| ApiError::UnknownMethod {
            method: request.method.clone(),
        })?;
        for class in method.rate_classes() {
            limits.take(*class, now)?;
        }
        self.require(method.capabilities())?;
        let decoded =
            ApiRequest::decode(method, &request.body).map_err(|error| error.to_api_error())?;
        self.require(&decoded.capabilities())?;
        for class in decoded.rate_classes() {
            limits.take(*class, now)?;
        }
        self.call(computer, decoded, now)
    }

    fn require(&self, needed: &[PhoneCapability]) -> Result<(), ApiError> {
        self.capabilities.require(needed)
    }

    fn call<C: Computer>(
        &mut self,
        computer: &mut C,
        request: ApiRequest,
        now: Instant,
    ) -> Result<ApiResponse, ApiError> {
        Ok(match request {
            ApiRequest::GetComputer(request) => {
                let mut info = computer.describe(&request.chat)?;
                info.methods = Method::ALL
                    .iter()
                    .map(|method| method.name().to_owned())
                    .collect();
                info.capabilities = self.capabilities.clone();
                if !self.capabilities.contains(PhoneCapability::View) {
                    info.accounts.clear();
                }
                ApiResponse::GetComputer(info)
            }
            ApiRequest::WatchComputer(_) => {
                computer.watch_computer()?;
                ApiResponse::WatchComputer(self.streams.watch_computer())
            }
            ApiRequest::StartAccount(request) => {
                ApiResponse::StartAccount(computer.start_account(request)?)
            }
            ApiRequest::ListFolders(request) => {
                ApiResponse::ListFolders(computer.list_folders(request)?)
            }
            ApiRequest::ListChats(query) => ApiResponse::ListChats(computer.list_chats(query)?),
            ApiRequest::OpenChat(request) => {
                self.streams.check_open(&request.chat)?;
                let chat = request.chat.clone();
                let opened = computer.open_chat(request)?;
                ApiResponse::OpenChat(self.streams.open_chat(chat, opened)?)
            }
            ApiRequest::CloseChat(request) => {
                let chat = request.chat.clone();
                computer.close_chat(request)?;
                self.streams.close_chat(&chat);
                ApiResponse::CloseChat(Done {})
            }
            ApiRequest::ChatItems(query) => ApiResponse::ChatItems(computer.chat_items(query)?),
            ApiRequest::ItemText(query) => ApiResponse::ItemText(computer.item_text(query)?),
            ApiRequest::ChatImage(query) => ApiResponse::ChatImage(computer.chat_image(query)?),
            ApiRequest::Command(command) => {
                ApiResponse::Command(fit_command_result(computer.command(command)?))
            }
            ApiRequest::StartChat(request) => ApiResponse::StartChat(computer.start_chat(request)?),
            ApiRequest::BeginImage(request) => {
                let upload = self.uploads.begin(&request, now)?;
                if let Err(error) = computer.begin_image(&request) {
                    self.uploads.cancel(&upload.upload);
                    return Err(error);
                }
                ApiResponse::BeginImage(upload)
            }
            ApiRequest::ImagePart(part) => ApiResponse::ImagePart(self.uploads.part(&part, now)?),
            ApiRequest::FinishImage(request) => {
                let image = self.uploads.finish(&request)?;
                ApiResponse::FinishImage(computer.add_image(image)?)
            }
            ApiRequest::CancelImage(request) => {
                self.uploads.cancel(&request.upload);
                ApiResponse::CancelImage(Done {})
            }
            ApiRequest::SetVisible(request) => {
                computer.set_visible(request)?;
                ApiResponse::SetVisible(Done {})
            }
            ApiRequest::SetNotifications(prefs) => {
                computer.set_notifications(prefs)?;
                ApiResponse::SetNotifications(Done {})
            }
            ApiRequest::Forget(_) => {
                computer.forget()?;
                ApiResponse::Forget(Done {})
            }
            ApiRequest::AccountOptions(request) => ApiResponse::AccountOptions(
                computer
                    .account_options(request)?
                    .for_phone(&self.capabilities),
            ),
            ApiRequest::MarkSeen(request) => {
                computer.mark_seen(request)?;
                ApiResponse::MarkSeen(Done {})
            }
            ApiRequest::AccountsOverview(_) => {
                ApiResponse::AccountsOverview(computer.accounts_overview()?)
            }
            ApiRequest::WatchAccounts(_) => {
                computer.watch_accounts()?;
                ApiResponse::WatchAccounts(self.streams.watch_accounts())
            }
            ApiRequest::UnwatchAccounts(_) => {
                self.streams.unwatch_accounts();
                computer.unwatch_accounts();
                ApiResponse::UnwatchAccounts(Done {})
            }
            ApiRequest::AccountDetail(request) => {
                ApiResponse::AccountDetail(computer.account_detail(request)?)
            }
            ApiRequest::StopAccount(request) => {
                ApiResponse::StopAccount(computer.stop_account(request)?)
            }
            ApiRequest::AccountAvatar(request) => {
                ApiResponse::AccountAvatar(computer.account_avatar(request)?)
            }
            ApiRequest::ResumeChat(request) => {
                ApiResponse::ResumeChat(computer.resume_chat(request)?)
            }
            ApiRequest::WatchCrew(_) => {
                computer.watch_crew()?;
                ApiResponse::WatchCrew(self.streams.watch_crew())
            }
            ApiRequest::UnwatchCrew(_) => {
                self.streams.unwatch_crew();
                computer.unwatch_crew();
                ApiResponse::UnwatchCrew(Done {})
            }
            ApiRequest::FollowCrewTask(request) => {
                let following = self.streams.follow_task(&request.task)?;
                if let Err(error) = computer.follow_task(&request) {
                    self.streams.unfollow_task(&request.task);
                    return Err(error);
                }
                ApiResponse::FollowCrewTask(following)
            }
            ApiRequest::UnfollowCrewTask(request) => {
                self.streams.unfollow_task(&request.task);
                computer.unfollow_task(&request.task);
                ApiResponse::UnfollowCrewTask(Done {})
            }
            ApiRequest::BeginCrewImage(request) => {
                let upload = self.uploads.begin_crew(&request, now)?;
                if let Err(error) = computer.begin_crew_image(&request) {
                    self.uploads.cancel(&upload.upload);
                    return Err(error);
                }
                ApiResponse::BeginCrewImage(upload)
            }
            ApiRequest::FinishCrewImage(request) => {
                let image = self.uploads.finish_crew(&request.upload, |owner| {
                    !matches!(owner, CrewImageFor::Member { .. })
                })?;
                ApiResponse::FinishCrewImage(computer.add_crew_image(image)?)
            }
            ApiRequest::SetCrewMemberImage(request) => {
                let picture = match &request.upload {
                    None => None,
                    Some(upload) => Some(self.uploads.finish_crew(upload, |owner| {
                        *owner
                            == CrewImageFor::Member {
                                project: request.project.clone(),
                                member: request.member.clone(),
                            }
                    })?),
                };
                ApiResponse::SetCrewMemberImage(computer.set_member_image(request, picture)?)
            }
            ApiRequest::WatchList(request) => {
                computer.watch_list(&request)?;
                ApiResponse::WatchList(self.streams.watch_list())
            }
            ApiRequest::UnwatchList(_) => {
                self.streams.unwatch_list();
                computer.unwatch_list();
                ApiResponse::UnwatchList(Done {})
            }
            request @ (ApiRequest::GetList(_)
            | ApiRequest::ListRows(_)
            | ApiRequest::ListPath(_)
            | ApiRequest::RenameChat(_)
            | ApiRequest::PinChat(_)
            | ApiRequest::MoveProject(_)
            | ApiRequest::ResetProjectOrder(_)
            | ApiRequest::DeleteChat(_)
            | ApiRequest::StartInProject(_)) => {
                let method = request.method();
                let response = computer.list(request)?;
                if response.method() != method {
                    return Err(ApiError::Internal);
                }
                response
            }
            request @ (ApiRequest::CrewOverview(_)
            | ApiRequest::CrewGoals(_)
            | ApiRequest::CrewGoal(_)
            | ApiRequest::CrewTasks(_)
            | ApiRequest::CrewTaskDetail(_)
            | ApiRequest::CrewTaskText(_)
            | ApiRequest::CrewTranscript(_)
            | ApiRequest::CrewHandbook(_)
            | ApiRequest::CrewMemberImage(_)
            | ApiRequest::CrewHostUsage(_)
            | ApiRequest::CrewLineups(_)
            | ApiRequest::CrewFolders(_)
            | ApiRequest::CrewChoices(_)
            | ApiRequest::StopCrewTask(_)
            | ApiRequest::StopCrewGoal(_)
            | ApiRequest::PauseCrew(_)
            | ApiRequest::HoldCrewMember(_)
            | ApiRequest::ResumeCrew(_)
            | ApiRequest::StartCrewGoal(_)
            | ApiRequest::OpenCrewGoal(_)
            | ApiRequest::SendCrewGoal(_)
            | ApiRequest::UpdateCrewGoal(_)
            | ApiRequest::LandCrewGoal(_)
            | ApiRequest::SendCrewTask(_)
            | ApiRequest::AnswerCrewTask(_)
            | ApiRequest::MoveCrewTask(_)
            | ApiRequest::MergeCrewTasks(_)
            | ApiRequest::CloseCrewTask(_)
            | ApiRequest::CreateCrewProject(_)
            | ApiRequest::UpdateCrewProject(_)
            | ApiRequest::DeleteCrewProject(_)
            | ApiRequest::AddCrewMember(_)
            | ApiRequest::UpdateCrewMember(_)
            | ApiRequest::RemoveCrewMember(_)
            | ApiRequest::MoveCrewMember(_)
            | ApiRequest::SetCrewHandbook(_)
            | ApiRequest::GiveCrewFolder(_)
            | ApiRequest::EndCrewRest(_)
            | ApiRequest::ApplyCrewLineup(_)
            | ApiRequest::DismissCrewLineup(_)) => {
                let method = request.method();
                let response = computer.crew(request)?;
                if response.method() != method {
                    return Err(ApiError::Internal);
                }
                response
            }
        })
    }

    /// Applies new switches at once: without `view` every stream stops, and once the phone may
    /// not send (without `send`, or without `view`, which sending needs too) every upload is
    /// dropped.
    pub fn set_capabilities(
        &mut self,
        capabilities: PhoneCapabilities,
    ) -> Result<CapabilitiesApplied, EncodeError> {
        let closed = if capabilities.contains(PhoneCapability::View) {
            Vec::new()
        } else {
            self.streams.close_all()
        };
        if capabilities.missing(SEND).is_some() {
            self.uploads.abandon_all();
        }
        self.capabilities = capabilities.clone();
        let event = self
            .streams
            .session_event(&SessionEvent::CapabilitiesChanged { capabilities })?;
        Ok(CapabilitiesApplied { event, closed })
    }

    /// The computer's last word: send it, then end the session.
    pub fn part(&mut self, reason: PartingReason) -> Result<Message, EncodeError> {
        self.streams
            .session_event(&SessionEvent::Parting { reason })
    }

    /// Drops uploads left waiting; see [`Uploads::expire`].
    pub fn expire(&mut self, now: Instant) -> Vec<String> {
        self.uploads.expire(now)
    }

    pub fn next_deadline(&self) -> Option<Instant> {
        self.uploads.next_deadline()
    }

    /// The session is over: the conversations whose viewer registration to drop.
    pub fn end(&mut self) -> Vec<ChatRef> {
        self.uploads.abandon_all();
        self.streams.close_all()
    }
}
