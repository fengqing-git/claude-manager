//! The method registry. Each method has a marker type tying its wire name to its parameter
//! and result types, so the daemon and its clients are typed end to end.

use cm_model::{Preferences, PresetSummary, Proxy};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use thiserror::Error;

use crate::account_archive::{
    AccountArchiveCreated, AccountArchiveImported, AccountArchiveSummary, ArchiveOperationTarget,
    CreateAccountArchive, OpenAccountArchive,
};
use crate::auth::{
    AuthStatus, RegisterAccount, SendAuthCode, SetAvatar, SignIn, SignInOptions, UpdateProfile,
};
use crate::avatar::{InstanceAvatar, SetInstanceAvatar};
use crate::backup::{BackupCreated, BackupSummary, CreateBackup, OpenBackup, RestoreReport};
use crate::browser::{BrowserStatus, OpenBrowser};
use crate::browser_local_service::{
    BrowserLocalService, BrowserLocalServicesQuery, RemoveBrowserLocalService,
    SetBrowserLocalService,
};
use crate::chat::{self, ChatHelloAnswer, ChatWatching, WatchChat};
use crate::chat_desktop::{AskChat, ChatAskAnswer, ChatDesktopQuery};
use crate::chat_host::{
    AttachChatHost, AttachTerminal, ChatHost, ChatHostAttached, ChatHostImage, ChatHostImageAdded,
    ChatHostImageTarget, ChatHostQuery, ChatHostTarget, NewChatHost, PutChatHostImage,
    UpdateChatHost,
};
use crate::chat_tasks::{ChatRunningTasks, RunningTasksQuery};
use crate::claude_launch::{ClaudeExtensionStatus, ClaudeLaunchOption};
use crate::components::{ComponentInfo, ComponentTarget, InstallComponent};
use crate::conversation_index::{ArrangeProjects, ConversationIndex, LinkConversation};
use crate::conversations::{
    ConversationDeleted, ConversationLabels, ConversationOrigin, ConversationOriginsQuery,
    ConversationSyncStatus, ConversationTarget, DeleteConversation, OpenConversation,
    PinConversation, RenameConversation,
};
use crate::desktop_app::{DesktopAppOpened, OpenDesktopApp};
use crate::disk::DiskUsage;
use crate::doctor::Check;
use crate::feedback::{
    AddFeedbackImage, ClaudeFeedback, ClaudeFeedbackSummary, ClaudeFeedbackTarget, FeedbackDraft,
    FeedbackImage, FeedbackImageTarget, FeedbackReceipt, FeedbackTarget, PrepareFeedback,
    SubmitFeedback,
};
use crate::guard::{GuardItem, GuardTarget};
use crate::instructions::{ClaudeInstructions, SetClaudeInstructions};
use crate::login::LoginTarget;
use crate::mcp::{
    HostControlStatus, McpServer, McpServerTarget, McpServers, NewMcpServer, SetMcpEnabled,
};
use crate::params::{
    AddFolder, CheckFolder, DeleteInstance, FolderTarget, InstanceTarget, NewInstance, NewProxy,
    PreferencesPatch, ProxyTarget, SetFolderAccess, ShutdownParams, StartInstance, StopAll,
    StopInstance, SubscribeParams, UpdateInstance, UpdateProxy,
};
use crate::params::{ResetParams, SetFolderReadOnly};
use crate::port_forward::{
    NewPortForward, PortForward, PortForwardTarget, PortInterface, UpdatePortForward,
};
use crate::proxy::{DraftProxy, ProxyCheck, ProxyLink, ProxyLinkPreview};
use crate::remote::{
    AnswerPairing, PairedPhone, PairedPhoneRemoved, PairingQr, PairingView, PhoneNoticeTarget,
    RemoteActivity, RemoteActivityQuery, RemoteStatus, RemovePairedPhone, SetRemoteEnabled,
    UpdatePairedPhone,
};
use crate::share_page::{
    SetSharePageEnabled, SetSharePageExpiry, SharePage, SharePageTarget, SharePages,
};
use crate::shortcuts::{InstallShortcuts, ShortcutStatus};
use crate::ssh_access::{ConnectSsh, SshAccess, SshAccessTest, SshConnected};
use crate::ssh_server::{
    ImportSshServers, InstallSshKey, NewSshServer, OpenSshTerminal, SetSshServerAccess,
    SshConfigHost, SshForwardTarget, SshImportResult, SshServer, SshServerActivity,
    SshServerTarget, SshTerminalOpened, SshTestResult, TestSshServer, UpdateSshServer,
};
use crate::status::{InstanceStatus, SessionInfo};
use crate::stream::{Attached, TailLogs, Tailing};
use crate::team::{
    AgentCli, AgentOptions, AgentOptionsQuery, CleanTeamJob, DeleteTeamJobs, DetectedHostAgent,
    HostAgent, HostAgentTarget, NewHostAgent, ReplyToTeamJob, SetTeam, TeamDeleted, TeamJob,
    TeamJobReport, TeamJobTarget, TeamSettings, UpdateHostAgent,
};
use crate::team_checks::{
    SetTeamProject, SetTeamReviewPolicy, SetTeamRisk, TeamProject, TeamProjectsQuery,
    TeamReviewPolicy,
};
use crate::team_live::{
    AddTeamImage, SteerTeamJob, TeamImageAdded, TeamSteered, TeamTranscript, TeamTranscriptQuery,
};
use crate::team_notify::{
    AdoptTeamJob, TeamNotification, TeamNotified, TeamTaskTools, TeamTaskToolsOpened,
};
use crate::team_orders::{
    AcceptTeamTask, CreateTeamTasks, EndTeamRest, MoveTeamTask, ReassignTeamTask, SendBackTeamTask,
    SetTeamFactory, TeamAcceptance, TeamJobHistory, TeamWatching, TeamWorkerRest, UpdateTeamTask,
};
use crate::team_questions::AnswerTeamQuestion;
use crate::teams::{
    DeleteTeam, MoveTeamRole, NewTeam, NewTeamRole, SetTeamMembers, SetTeamMemory,
    SetTeamRoleImage, Team, TeamMemory, TeamRoleImage, TeamRoleTarget, TeamTarget, UpdateTeam,
    UpdateTeamRole,
};
use crate::teams_checks::{SetTeamsProject, SetTeamsReviewPolicy, TeamsProject, TeamsReviewPolicy};
use crate::teams_dispatch::{PlaceTeamTask, SetTeamDispatchPolicy, SetTeamRoleKinds};
use crate::teams_goals::{
    StartTeamGoal, TeamActivityPage, TeamActivityQuery, TeamGoal, TeamGoalTarget, UpdateTeamGoal,
};
use crate::teams_integration::{LandTeamGoal, TeamIntegration};
use crate::teams_matrix::{SetTeamGoalMatrix, TeamGoalMatrix};
use crate::teams_outcomes::{TeamOutcomeStat, TeamOutcomesQuery};
use crate::teams_profiles::{SetTeamWorkerProfile, TeamWorkerProfile};
use crate::teams_suggestions::{ActOnTeamSuggestion, TeamSuggestion};
use crate::teams_work::{
    CreateTeamRoleTasks, HoldTeamWorker, TeamHandoffView, TeamRelated, TeamWorkerView,
};
use crate::update::{UpdateFile, UpdateStatus};
use crate::usage::{InstanceUsage, UsageQuery};
use crate::view::{self, FolderView, InstanceView, Snapshot};
use crate::wallpaper::{
    BeginWallpaperUpload, SetWallpaper, Wallpaper, WallpaperChunk, WallpaperQuery, WallpaperUpload,
};
use crate::web_sign_in::{BrowserLink, LinkedIdentity, Passkey, PasskeyTarget, StartWebSignIn};

pub trait Method {
    const NAME: &'static str;
    type Params: Serialize + DeserializeOwned + Send + 'static;
    type Output: Serialize + DeserializeOwned + Send + 'static;
}

/// A method answered with a single response on a request connection.
pub trait Unary: Method {}

/// A method that turns its own connection into a stream once it succeeds.
pub trait Streaming: Method {}

#[derive(Debug, Error)]
pub enum DecodeError {
    #[error("unknown method {0:?}")]
    UnknownMethod(String),
    #[error("invalid parameters for {method}")]
    Params {
        method: &'static str,
        #[source]
        source: serde_json::Error,
    },
}

macro_rules! methods {
    (
        $(#[$call_meta:meta])*
        $call:ident: $kind:ident, $names:ident;
        $($(#[$meta:meta])* $name:literal => $marker:ident($params:ty) -> $output:ty;)+
    ) => {
        $(
            $(#[$meta])*
            #[derive(Debug)]
            pub enum $marker {}

            impl Method for $marker {
                const NAME: &'static str = $name;
                type Params = $params;
                type Output = $output;
            }

            impl $kind for $marker {}
        )+

        /// A decoded request, one variant per method.
        $(#[$call_meta])*
        #[derive(Debug)]
        pub enum $call {
            $($marker($params),)+
        }

        impl $call {
            pub fn decode(method: &str, params: Value) -> Result<Self, DecodeError> {
                match method {
                    $($name => serde_json::from_value(params)
                        .map(Self::$marker)
                        .map_err(|source| DecodeError::Params { method: $name, source }),)+
                    other => Err(DecodeError::UnknownMethod(other.to_owned())),
                }
            }

            pub fn name(&self) -> &'static str {
                match self {
                    $(Self::$marker(_) => $name,)+
                }
            }
        }

        pub const $names: &[&str] = &[$($name),+];
    };
}

methods! {
    Call: Unary, METHODS;
    "system.status" => SystemStatus(()) -> view::SystemStatus;
    "auth.status" => AuthStatusGet(()) -> AuthStatus;
    /// Whether sending a code needs Turnstile; never fails over the server, whose silence
    /// means it does.
    "auth.signInOptions" => AuthSignInOptions(()) -> SignInOptions;
    /// Sends an email code after the server checked the Turnstile token.
    "auth.sendCode" => AuthSendCode(SendAuthCode) -> ();
    "auth.register" => AuthRegister(RegisterAccount) -> AuthStatus;
    "auth.login" => AuthLogin(SignIn) -> AuthStatus;
    "auth.logout" => AuthLogout(()) -> AuthStatus;
    /// Starts signing in in the system browser and answers where the browser should go;
    /// `auth.changed` follows with `webSignIn` waiting. Ends the one before, if any.
    "auth.startWebSignIn" => AuthStartWebSignIn(StartWebSignIn) -> BrowserLink;
    /// Stops waiting for the browser and forgets a failed sign-in in it.
    "auth.cancelWebSignIn" => AuthCancelWebSignIn(()) -> AuthStatus;
    /// The signed-in person's passkeys, oldest first.
    "auth.passkeys" => AuthPasskeys(()) -> Vec<Passkey>;
    "auth.removePasskey" => AuthRemovePasskey(PasskeyTarget) -> ();
    /// A one-time page for the system browser that adds a passkey.
    "auth.addPasskey" => AuthAddPasskey(()) -> BrowserLink;
    /// The GitHub and Google accounts the signed-in person signed in with.
    "auth.identities" => AuthIdentities(()) -> Vec<LinkedIdentity>;
    "profile.update" => ProfileUpdate(UpdateProfile) -> AuthStatus;
    "profile.setAvatar" => ProfileSetAvatar(SetAvatar) -> AuthStatus;
    "profile.removeAvatar" => ProfileRemoveAvatar(()) -> AuthStatus;
    "update.status" => UpdateStatusGet(()) -> UpdateStatus;
    /// Asks the server now; answers once it answered (or failed).
    "update.check" => UpdateCheck(()) -> UpdateStatus;
    /// Starts downloading `latest` and answers at once; progress follows as `update.changed`.
    "update.download" => UpdateDownload(()) -> UpdateStatus;
    /// The downloaded, verified update, for the app shell that installs it; `not_found` when
    /// none is ready.
    "update.file" => UpdateFileGet(()) -> UpdateFile;
    "system.snapshot" => SystemSnapshot(()) -> Snapshot;
    /// Answers before the daemon starts shutting down.
    "system.shutdown" => SystemShutdown(ShutdownParams) -> ();
    /// Checks what accounts need, from disk space to the terminal commands.
    "system.doctor" => SystemDoctor(()) -> Vec<Check>;
    /// What the app's data takes on disk, by category and account.
    "system.diskUsage" => SystemDiskUsage(()) -> DiskUsage;
    /// Gathers this computer's logs and reports for a bug report, cleaned of secrets, into a
    /// draft that stays on this computer; lists what could be attached.
    "feedback.prepare" => FeedbackPrepare(PrepareFeedback) -> FeedbackDraft;
    /// Adds a screenshot to a draft, re-encoded as PNG without its metadata.
    "feedback.addImage" => FeedbackAddImage(AddFeedbackImage) -> FeedbackImage;
    "feedback.removeImage" => FeedbackRemoveImage(FeedbackImageTarget) -> ();
    /// Sends the report with the chosen attachments; `feedback.progress` events follow until
    /// it answers. Refused with `auth_required` when nobody is signed in.
    "feedback.submit" => FeedbackSubmit(SubmitFeedback) -> FeedbackReceipt;
    /// Stops a sending report and forgets the draft and everything it gathered.
    "feedback.discard" => FeedbackDiscard(FeedbackTarget) -> ();
    /// Reports the accounts' Claude sent by itself with the built-in `cm-feedback` tool,
    /// newest first.
    "feedback.claudeList" => FeedbackClaudeList(()) -> Vec<ClaudeFeedbackSummary>;
    /// Exactly what one of them sent: its text, the files and the screenshots.
    "feedback.claudeGet" => FeedbackClaudeGet(ClaudeFeedbackTarget) -> ClaudeFeedback;
    /// The signed-in person's pages on the share server and how much of their allowance
    /// they take; `auth_required` when nobody is signed in.
    "sharePage.list" => SharePageList(()) -> SharePages;
    /// Turns a page's link off (kept, showing that it was turned off) or back on.
    "sharePage.setEnabled" => SharePageSetEnabled(SetSharePageEnabled) -> SharePage;
    /// When a page's link stops working by itself, or never.
    "sharePage.setExpiry" => SharePageSetExpiry(SetSharePageExpiry) -> SharePage;
    /// Deletes a page and its files from the server; the link stops working.
    "sharePage.delete" => SharePageDelete(SharePageTarget) -> ();
    /// Stops everything and deletes every account, proxy, shared folder, and preference.
    /// Downloaded components stay.
    "system.reset" => SystemReset(ResetParams) -> ();
    /// Events follow on the same connection, starting with a snapshot.
    "events.subscribe" => EventsSubscribe(SubscribeParams) -> ();
    "instance.list" => InstanceList(()) -> Vec<InstanceView>;
    "instance.get" => InstanceGet(InstanceTarget) -> InstanceView;
    "instance.create" => InstanceCreate(NewInstance) -> InstanceView;
    "instance.update" => InstanceUpdate(UpdateInstance) -> InstanceView;
    "instance.delete" => InstanceDelete(DeleteInstance) -> ();
    /// Keeps a square of the picture as the account's avatar, re-encoded as a 512-pixel PNG
    /// without metadata; `avatar_invalid` for what it can't read, changing nothing.
    "instance.setAvatar" => InstanceSetAvatar(SetInstanceAvatar) -> InstanceView;
    /// Goes back to the account's initial on its color.
    "instance.clearAvatar" => InstanceClearAvatar(InstanceTarget) -> InstanceView;
    /// The account's picture, `null` when it has none.
    "instance.avatar" => InstanceAvatarGet(InstanceTarget) -> Option<InstanceAvatar>;
    "instance.start" => InstanceStart(StartInstance) -> InstanceStatus;
    "instance.stop" => InstanceStop(StopInstance) -> InstanceStatus;
    "instance.restart" => InstanceRestart(StartInstance) -> InstanceStatus;
    "instance.stopAll" => InstanceStopAll(StopAll) -> ();
    "instance.sessions" => InstanceSessions(InstanceTarget) -> Vec<SessionInfo>;
    /// What the account's Linux costs this computer now: CPU, memory, disk; the app asks every
    /// few seconds while the account is on screen. Never starts Linux.
    "instance.usage" => InstanceUsageGet(UsageQuery) -> InstanceUsage;
    /// `~/.claude/CLAUDE.md` inside the account's Linux; `instance_not_running` unless it
    /// runs. Never starts it.
    "instructions.get" => InstructionsGet(InstanceTarget) -> ClaudeInstructions;
    /// Saves `~/.claude/CLAUDE.md` if it still holds the given revision; never starts Linux.
    "instructions.set" => InstructionsSet(SetClaudeInstructions) -> ClaudeInstructions;
    /// The real machines an account's hardware profile can be built from, for this host.
    "hardware.presets" => HardwarePresets(()) -> Vec<PresetSummary>;
    /// The launch options an account can turn on for its `claude` sessions.
    "claude.launchOptions" => ClaudeLaunchOptions(()) -> Vec<ClaudeLaunchOption>;
    "browser.open" => BrowserOpen(OpenBrowser) -> BrowserStatus;
    "browser.close" => BrowserClose(InstanceTarget) -> BrowserStatus;
    "browser.status" => BrowserStatusGet(InstanceTarget) -> BrowserStatus;
    /// Reads the account browser's profile on disk; never opens the browser.
    "browser.claudeExtension" => BrowserClaudeExtension(InstanceTarget) -> ClaudeExtensionStatus;
    "browser.localServices.list" => BrowserLocalServicesList(BrowserLocalServicesQuery) -> Vec<BrowserLocalService>;
    "browser.localServices.set" => BrowserLocalServiceSet(SetBrowserLocalService) -> BrowserLocalService;
    "browser.localServices.remove" => BrowserLocalServiceRemove(RemoveBrowserLocalService) -> ();
    "proxy.list" => ProxyList(()) -> Vec<Proxy>;
    "proxy.create" => ProxyCreate(NewProxy) -> Proxy;
    "proxy.update" => ProxyUpdate(UpdateProxy) -> Proxy;
    "proxy.delete" => ProxyDelete(ProxyTarget) -> ();
    /// Asks for the exit address through a saved proxy.
    "proxy.test" => ProxyTest(ProxyTarget) -> ProxyCheck;
    /// Asks for the exit address through proxy settings that are not saved yet.
    "proxy.testDraft" => ProxyTestDraft(DraftProxy) -> ProxyCheck;
    /// Reads a share link or Xray outbound JSON without saving it.
    "proxy.parseLink" => ProxyParseLink(ProxyLink) -> ProxyLinkPreview;
    "folder.list" => FolderList(()) -> Vec<FolderView>;
    "folder.add" => FolderAdd(AddFolder) -> FolderView;
    "folder.setAccess" => FolderSetAccess(SetFolderAccess) -> FolderView;
    /// Lets one account that sees the folder change it, or only read it.
    "folder.setReadOnly" => FolderSetReadOnly(SetFolderReadOnly) -> FolderView;
    "folder.remove" => FolderRemove(FolderTarget) -> ();
    /// Shares a changed folder again, accepting what is now at its path.
    "folder.refresh" => FolderRefresh(FolderTarget) -> FolderView;
    "folder.check" => FolderCheck(CheckFolder) -> view::FolderCheck;
    /// The account's own folder on this computer ("This computer"), made and shared with that
    /// account alone the first time; the same folder every time after.
    "folder.workspace" => FolderWorkspace(InstanceTarget) -> FolderView;
    "prefs.get" => PrefsGet(()) -> Preferences;
    "prefs.update" => PrefsUpdate(PreferencesPatch) -> Preferences;
    /// Starts sending a picture for the wallpaper, too large for one frame; `avatar_invalid`
    /// when it is empty or larger than `MAX_WALLPAPER_INPUT_BYTES`.
    "wallpaper.beginUpload" => WallpaperBeginUpload(BeginWallpaperUpload) -> WallpaperUpload;
    /// The next bytes of an upload, in order.
    "wallpaper.uploadChunk" => WallpaperUploadChunk(WallpaperChunk) -> ();
    /// Keeps a whole upload as the app's wallpaper, re-encoded as a JPEG of at most
    /// `WALLPAPER_MAX_EDGE` pixels without metadata; `prefs.changed` carries its version once
    /// it is in place. `avatar_invalid` for what it can't read, changing nothing.
    "wallpaper.set" => WallpaperSet(SetWallpaper) -> Preferences;
    /// Removes the wallpaper; nothing changes when there is none.
    "wallpaper.clear" => WallpaperClear(()) -> Preferences;
    /// The wallpaper as a JPEG, scaled down to `maxEdge` when given; `null` when there is none.
    "wallpaper.get" => WallpaperGet(WallpaperQuery) -> Option<Wallpaper>;
    /// Asks the login shell what each command name runs.
    "shortcuts.status" => ShortcutsStatus(()) -> ShortcutStatus;
    /// Never replaces anything that is not a Claude Manager link; reports `shortcut_conflict`.
    "shortcuts.install" => ShortcutsInstall(InstallShortcuts) -> ShortcutStatus;
    /// Removes only Claude Manager's own links and `PATH` block.
    "shortcuts.uninstall" => ShortcutsUninstall(()) -> ShortcutStatus;
    /// Writes an encrypted backup of the settings; never replaces a file without `overwrite`.
    "backup.create" => BackupCreate(CreateBackup) -> BackupCreated;
    "backup.inspect" => BackupInspect(OpenBackup) -> BackupSummary;
    /// Refused with `busy` while any account is up. Restoring the same file again changes
    /// nothing more.
    "backup.restore" => BackupRestore(OpenBackup) -> RestoreReport;
    "account.archive.create" => AccountArchiveCreate(CreateAccountArchive) -> AccountArchiveCreated;
    "account.archive.inspect" => AccountArchiveInspect(OpenAccountArchive) -> AccountArchiveSummary;
    "account.archive.import" => AccountArchiveImport(OpenAccountArchive) -> AccountArchiveImported;
    /// Stops the named export, inspection or import; it then fails with `cancelled`. An import
    /// that is already adding the account finishes. Nothing happens when it already ended.
    "account.archive.cancel" => AccountArchiveCancel(ArchiveOperationTarget) -> ();
    "components.list" => ComponentsList(()) -> Vec<ComponentInfo>;
    /// Starts installing the newest version and answers at once; `component.changed`
    /// events follow.
    "components.install" => ComponentsInstall(InstallComponent) -> ComponentInfo;
    "components.cancel" => ComponentsCancel(ComponentTarget) -> ComponentInfo;
    /// Accounts that already exist keep working; new ones need the component again.
    "components.remove" => ComponentsRemove(ComponentTarget) -> ComponentInfo;
    "login.dismiss" => LoginDismiss(LoginTarget) -> ();
    /// What the git guard took out of shared repositories, newest first.
    "guard.list" => GuardList(()) -> Vec<GuardItem>;
    /// Puts back what the git guard took out, only if the file is still as it left it.
    "guard.restore" => GuardRestore(GuardTarget) -> GuardItem;
    /// This computer's MCP servers offered to the accounts' Claude Code, read afresh.
    "mcp.list" => McpList(()) -> McpServers;
    /// Turns a server on or off for one account; sessions started afterwards follow.
    "mcp.setEnabled" => McpSetEnabled(SetMcpEnabled) -> McpServer;
    /// Adds a server in Claude Manager; refused with `invalid_request` for a name in use.
    "mcp.add" => McpAdd(NewMcpServer) -> McpServer;
    /// Removes a server added in Claude Manager; the ones configured in Claude Code can only
    /// be turned off.
    "mcp.remove" => McpRemove(McpServerTarget) -> ();
    /// Permissions the `host` server needs on this computer, and the accounts using it now.
    "host.status" => HostStatus(()) -> HostControlStatus;
    /// Ends every account's control of this computer at once, with what it started there.
    "host.stop" => HostStop(()) -> ();
    "port.list" => PortList(()) -> Vec<PortForward>;
    "port.interfaces" => PortInterfaces(()) -> Vec<PortInterface>;
    "port.add" => PortAdd(NewPortForward) -> PortForward;
    "port.update" => PortUpdate(UpdatePortForward) -> PortForward;
    "port.remove" => PortRemove(PortForwardTarget) -> ();
    /// Every account, with whether this computer's `ssh` may reach its Linux.
    "ssh.list" => SshList(()) -> Vec<SshAccess>;
    /// Adds the account to the user's SSH settings. Refused with `ssh_alias_conflict`,
    /// `ssh_config_not_writable` or `ssh_client_missing`, changing nothing.
    "ssh.enable" => SshEnable(InstanceTarget) -> SshAccess;
    /// Takes the account out of the user's SSH settings and ends its connections.
    "ssh.disable" => SshDisable(InstanceTarget) -> SshAccess;
    /// Signs in with this computer's `ssh`; never starts the account.
    "ssh.test" => SshTest(InstanceTarget) -> SshAccessTest;
    /// Every registered SSH server, by name.
    "sshServer.list" => SshServerList(()) -> Vec<SshServer>;
    /// Registers a server; refused with `name_taken`, `invalid_host`, `invalid_port`,
    /// `ssh_key_invalid`, `ssh_key_passphrase_required` or, when `generate` installs its key,
    /// any error of signing in, saving nothing.
    "sshServer.add" => SshServerAdd(NewSshServer) -> SshServer;
    /// Replaces the server's settings; open connections made with the old ones are closed.
    "sshServer.update" => SshServerUpdate(UpdateSshServer) -> SshServer;
    /// Forgets the server and its secret, ending what uses it. Refused with
    /// `ssh_server_in_use` while another server jumps through it.
    "sshServer.remove" => SshServerRemove(SshServerTarget) -> ();
    /// Which accounts' Claude may use the server; their new calls follow at once.
    "sshServer.setAccess" => SshServerSetAccess(SetSshServerAccess) -> SshServer;
    /// Connects and signs in without saving anything, unless the user accepted a new host key
    /// for a saved server. Failures come back in the result, not as an error.
    "sshServer.test" => SshServerTest(TestSshServer) -> SshTestResult;
    /// Adds the server's key to its `authorized_keys` by signing in once with a password.
    "sshServer.installKey" => SshServerInstallKey(InstallSshKey) -> SshServer;
    /// The hosts of the user's `~/.ssh/config` that can be imported.
    "sshServer.scanConfig" => SshServerScanConfig(()) -> Vec<SshConfigHost>;
    /// Registers hosts of `~/.ssh/config`, each on its own; one failure does not stop the rest.
    "sshServer.import" => SshServerImport(ImportSshServers) -> Vec<SshImportResult>;
    /// What each server is doing now: pooled connections, jobs, transfers, forwarded ports.
    "sshServer.activity" => SshServerActivityList(()) -> Vec<SshServerActivity>;
    /// Closes a forwarded port an account's Claude opened.
    "sshServer.closeForward" => SshServerCloseForward(SshForwardTarget) -> ();
    /// Where a conversation is open right now: this computer's own Claude Code and the
    /// running accounts. Places that cannot be asked in time are left out.
    "conversations.inUse" => ConversationsInUse(ConversationTarget) -> Vec<OpenConversation>;
    /// Which account started each of these conversations, for those an account started.
    /// Refused with `invalid_request` past `MAX_ORIGIN_QUERY` sessions.
    "conversations.origins" => ConversationsOrigins(ConversationOriginsQuery) -> Vec<ConversationOrigin>;
    /// Every account's conversation sync: whether it runs, how many projects' conversations the
    /// account sees, and why not when it fails. One account that cannot be asked does not fail
    /// the answer.
    "conversations.status" => ConversationsStatus(()) -> Vec<ConversationSyncStatus>;
    /// The titles the person gave the account's conversations and which are pinned.
    "conversations.labels" => ConversationsLabels(InstanceTarget) -> ConversationLabels;
    /// Gives a conversation the person's own title, or takes it away; Claude Code's files are
    /// not touched. `invalid_request` for a session that is not a Claude Code session id, or a
    /// title longer than `MAX_CONVERSATION_TITLE` characters or with control characters.
    "conversations.rename" => ConversationsRename(RenameConversation) -> ConversationLabels;
    /// Pins a conversation to the top of the account's list, after those pinned before it.
    "conversations.pin" => ConversationsPin(PinConversation) -> ConversationLabels;
    /// Deletes a conversation for good: its record and the files that belong to it alone, in
    /// this computer's conversation library or the account's own conversations and in Linux,
    /// with its title and pin. `instance_not_running` unless the account's Linux runs;
    /// `conversation_in_use` while it is open on this computer, in another account, or (unless
    /// `stop`) in this account's Linux; `not_found` when nothing of it is left.
    "conversations.delete" => ConversationsDelete(DeleteConversation) -> ConversationDeleted;
    /// Every conversation the account has: on this computer while conversation sync is on (also
    /// while its Linux is stopped), else from its Linux, or the last list Linux gave while it
    /// does not run. Grouped by project folder in the person's order, with sub-session links.
    "conversations.index" => ConversationsIndex(InstanceTarget) -> ConversationIndex;
    /// Puts the account's project folders in the person's order; `invalid_request` past
    /// `MAX_ARRANGED_PROJECTS`, for a path longer than `MAX_PROJECT_PATH` or named twice.
    "conversations.arrangeProjects" => ConversationsArrangeProjects(ArrangeProjects) -> ();
    /// Records which conversation a sub-session was started from, or forgets it.
    /// `invalid_request` for ids that are not Claude Code session ids, or a link to itself.
    "conversations.link" => ConversationsLink(LinkConversation) -> ();
    /// Whether an account may hand tasks to other accounts, and to which.
    "team.get" => TeamGet(InstanceTarget) -> TeamSettings;
    /// Replaces the account's setting. Refused with `invalid_request` for itself or an
    /// unknown account in `helpers`.
    "team.set" => TeamSet(SetTeam) -> TeamSettings;
    /// Every task on this computer that is not cleared yet, newest first.
    "team.jobs" => TeamJobs(()) -> Vec<TeamJob>;
    /// Pauses a task when its current step ends; `team.job` events follow.
    "team.pause" => TeamPause(TeamJobTarget) -> TeamJob;
    /// Continues a paused task in the same conversation and branch.
    "team.resume" => TeamResume(TeamJobTarget) -> TeamJob;
    /// Runs a failed or paused task again with the same worker, once whatever stopped it is
    /// fixed: its conversation goes on with a short note on why the last run stopped (cause
    /// `retry`), and no review round is used. Without a conversation it starts over.
    "team.retry" => TeamRetry(TeamJobTarget) -> TeamJob;
    /// Ends a task for good; its branch and conversation stay.
    "team.cancel" => TeamCancel(TeamJobTarget) -> TeamJob;
    /// Sends the helper a follow-up from the app; it continues the same conversation and
    /// branch. Refused like a reply from the main account's Claude.
    "team.reply" => TeamReply(ReplyToTeamJob) -> TeamJob;
    /// The helper's full report with the branch's changes.
    "team.report" => TeamReport(TeamJobTarget) -> TeamJobReport;
    /// Removes a task's worktree, and its branch when asked. Refused while the task runs.
    "team.clean" => TeamClean(CleanTeamJob) -> TeamJob;
    /// What the helper did and said so far, a page at a time; `team.jobEvents` events carry
    /// what comes next.
    "team.transcript" => TeamTranscriptGet(TeamTranscriptQuery) -> TeamTranscript;
    /// Holds an image for the next `team.steer` of the task, for a while.
    "team.addImage" => TeamAddImage(AddTeamImage) -> TeamImageAdded;
    /// A message from the user to the helper at any time: read while it works when it can,
    /// otherwise when the run ends, after an interruption, or as the next run. Refused like
    /// `team.reply` when the task cannot go on.
    "team.steer" => TeamSteer(SteerTeamJob) -> TeamSteered;
    /// Deletes tasks: their records, reports and transcripts. A running task is cancelled first
    /// only with `cancel`; the worktree and branch go only with `clean`. `team.jobRemoved`
    /// follows for each deleted one.
    "team.delete" => TeamDelete(DeleteTeamJobs) -> TeamDeleted;
    /// Names the main account's conversation a task was handed out in: the task's parent,
    /// where its notifications go. The first one named stays.
    "team.adopt" => TeamAdopt(AdoptTeamJob) -> TeamJob;
    /// Every notification waiting for its conversation, oldest first.
    "team.notifications" => TeamNotifications(()) -> Vec<TeamNotification>;
    /// Notifications the app delivered or the person dismissed; `team.notifications` follows.
    "team.notified" => TeamNotifiedMark(TeamNotified) -> ();
    /// Adds tasks to the main account's queue (at most `MAX_NEW_TASKS`); the scheduler starts
    /// them when an eligible worker has room. `invalid_request` for a folder not shared with the
    /// account, an unknown dependency or one that makes a cycle.
    "team.create" => TeamCreate(CreateTeamTasks) -> Vec<TeamJob>;
    /// Changes a task's title, text, criteria, priority, eligibility or dependencies.
    "team.update" => TeamUpdate(UpdateTeamTask) -> TeamJob;
    /// Moves a waiting task in its main account's queue.
    "team.move" => TeamMove(MoveTeamTask) -> TeamJob;
    /// Accepts a task the main account reviewed (`review`, or one paused, failed or sent back).
    "team.accept" => TeamAccept(AcceptTeamTask) -> TeamJob;
    /// Sends a task back to its worker and conversation with feedback (`changes_requested`).
    "team.sendBack" => TeamSendBack(SendBackTeamTask) -> TeamJob;
    /// Frees a waiting task from a worker it cannot go on with; the conversation stays behind.
    "team.reassign" => TeamReassign(ReassignTeamTask) -> TeamJob;
    /// Answers the open question of a task in `waiting_answer`: the same worker continues
    /// with it, at the head of its priority.
    "team.answer" => TeamAnswerQuestion(AnswerTeamQuestion) -> TeamJob;
    /// Every round of a task: the task, each run, each review, oldest first.
    "team.history" => TeamHistory(TeamJobTarget) -> TeamJobHistory;
    /// Turns a main account's factory on (開工) or off (暫停); `team.changed` follows.
    "team.setFactory" => TeamSetFactory(SetTeamFactory) -> TeamSettings;
    /// The conversations one window shows now; the daemon never resumes those in the
    /// background.
    "team.watching" => TeamWatchingSet(TeamWatching) -> ();
    /// Background acceptance runs under way or ended lately, one per conversation.
    "team.acceptances" => TeamAcceptances(()) -> Vec<TeamAcceptance>;
    /// Workers that take no new tasks for now, and until when (`team.rests` event).
    "team.rests" => TeamRests(()) -> Vec<TeamWorkerRest>;
    /// Ends a worker's rest for its usage limit or its failed starts now, so that the next
    /// task tries it; a limit it is still at sets the rest again. Holds (signed out, short of
    /// memory, out of room for connections) stay. Answers with who rests now.
    "team.endRest" => TeamEndRest(EndTeamRest) -> Vec<TeamWorkerRest>;
    /// How much usage each account that some main account lists has left, as its Claude Code
    /// last said (`team.quota` event).
    "team.quota" => TeamQuota(()) -> Vec<crate::TeamAccountQuota>;
    /// The main account's projects with settings (their check commands, 驗收指令).
    "team.projects" => TeamProjects(TeamProjectsQuery) -> Vec<TeamProject>;
    /// Sets a project's check command or its time limit. `invalid_request` for a folder not
    /// shared with the main account.
    "team.setProject" => TeamSetProject(SetTeamProject) -> TeamProject;
    /// How often the main account's conversations are woken for review.
    "team.reviewPolicy" => TeamReviewPolicyGet(InstanceTarget) -> TeamReviewPolicy;
    "team.setReviewPolicy" => TeamSetReviewPolicy(SetTeamReviewPolicy) -> TeamReviewPolicy;
    /// Marks a task high-risk (its review wakes the main account at once) or not.
    "team.setRisk" => TeamSetRisk(SetTeamRisk) -> TeamJob;
    /// The agents on this computer the user registered, checked afresh.
    "team.agents" => TeamAgents(()) -> Vec<HostAgent>;
    /// Agent programs found on this computer's `PATH`, with their versions.
    "team.detectAgents" => TeamDetectAgents(()) -> Vec<DetectedHostAgent>;
    /// The agent CLIs Claude Manager knows how to run unattended (kind `cli`).
    "team.agentCatalog" => TeamAgentCatalog(()) -> Vec<AgentCli>;
    /// Registers an agent; refused with `invalid_request` for a program that is not an
    /// absolute path to an executable file or a name already in use.
    "team.addAgent" => TeamAddAgent(NewHostAgent) -> HostAgent;
    "team.updateAgent" => TeamUpdateAgent(UpdateHostAgent) -> HostAgent;
    /// Refused while one of its tasks runs; main accounts stop listing it.
    "team.removeAgent" => TeamRemoveAgent(HostAgentTarget) -> ();
    /// Runs the program's `--version` again and returns the agent with the result.
    "team.checkAgent" => TeamCheckAgent(HostAgentTarget) -> HostAgent;
    /// Asks the agent program which models and reasoning efforts it offers (cached briefly).
    "team.agentOptions" => TeamAgentOptions(AgentOptionsQuery) -> AgentOptions;
    /// A task's handoff pack (交接包), who worked on it and who would take it next.
    "team.handoff" => TeamHandoffGet(TeamJobTarget) -> TeamHandoffView;
    /// What touches a task, read-only: the team's tasks in the same repository, those waiting
    /// for it and those it waits for (其他角色現在).
    "team.related" => TeamRelatedGet(TeamJobTarget) -> TeamRelated;
    /// Every role-based team, in the order they were made (`docs/role-teams.md`).
    "teams.list" => TeamsList(()) -> Vec<Team>;
    /// A new team with 監工 (and the preset roles unless `withPresets` is false), no members.
    /// `invalid_request` past `MAX_TEAMS`, for a bad name or a folder not shared.
    "teams.create" => TeamsCreate(NewTeam) -> Team;
    "teams.update" => TeamsUpdate(UpdateTeam) -> Team;
    /// Deletes the team with its goals, tasks, packs, memory and activity; worktrees, branches
    /// and conversations stay. `busy` while something of it runs, unless `cancel`.
    "teams.delete" => TeamsDelete(DeleteTeam) -> ();
    "teams.addRole" => TeamsAddRole(NewTeamRole) -> Team;
    "teams.updateRole" => TeamsUpdateRole(UpdateTeamRole) -> Team;
    /// Refused for 監工, and while the role has unfinished tasks.
    "teams.removeRole" => TeamsRemoveRole(TeamRoleTarget) -> Team;
    "teams.moveRole" => TeamsMoveRole(MoveTeamRole) -> Team;
    /// Gives the role a picture of the person's; `invalid_request` for a file that is not a
    /// picture or is too large.
    "teams.setRoleImage" => TeamsSetRoleImage(SetTeamRoleImage) -> Team;
    "teams.roleImage" => TeamsRoleImage(TeamRoleTarget) -> Option<TeamRoleImage>;
    /// Replaces a role's members, in switching order, each with its own concurrency.
    "teams.setMembers" => TeamsSetMembers(SetTeamMembers) -> Team;
    "teams.memory" => TeamsMemoryGet(TeamTarget) -> TeamMemory;
    "teams.setMemory" => TeamsSetMemory(SetTeamMemory) -> TeamMemory;
    /// The team's projects with a check command (驗收指令) or time limit, by folder.
    "teams.projects" => TeamsProjects(TeamTarget) -> Vec<TeamsProject>;
    /// Sets a project's check; `invalid_request` for a folder that is not a git repository in
    /// one of the team's folders, a command too long or a time limit out of range.
    "teams.setProject" => TeamsSetProject(SetTeamsProject) -> TeamsProject;
    "teams.reviewPolicy" => TeamsReviewPolicyGet(TeamTarget) -> TeamsReviewPolicy;
    "teams.setReviewPolicy" => TeamsSetReviewPolicy(SetTeamsReviewPolicy) -> TeamsReviewPolicy;
    /// Tasks the person hands to roles from the app; queued for the scheduler.
    "teams.createTasks" => TeamsCreateTasks(CreateTeamRoleTasks) -> Vec<crate::team::TeamJob>;
    /// Every account and agent that is a member somewhere, as the scheduler sees it.
    "teams.workers" => TeamsWorkers(()) -> Vec<TeamWorkerView>;
    /// Pauses a member everywhere (暫停這位成員) or lets it work again.
    "teams.holdWorker" => TeamsHoldWorker(HoldTeamWorker) -> TeamWorkerView;
    /// A page of a team's activity feed.
    "teams.activity" => TeamsActivity(TeamActivityQuery) -> TeamActivityPage;
    /// The team's goals (main conversations), newest first, archived ones included.
    "teams.goals" => TeamsGoals(TeamTarget) -> Vec<TeamGoal>;
    /// Starts a new main conversation on the team's first available 監工 member.
    "teams.startGoal" => TeamsStartGoal(StartTeamGoal) -> TeamGoal;
    /// Makes sure a lead runs the goal and answers where to watch it.
    "teams.openGoal" => TeamsOpenGoal(TeamGoalTarget) -> TeamGoal;
    "teams.updateGoal" => TeamsUpdateGoal(UpdateTeamGoal) -> TeamGoal;
    /// Every account and agent on this computer with its profile: strengths, cost, where it
    /// runs (`docs/team-dispatch.md`); the `teams.profiles` event follows.
    "teams.profiles" => TeamsProfiles(()) -> Vec<TeamWorkerProfile>;
    /// Replaces the person's own strengths or cost for a worker, in every team.
    "teams.setProfile" => TeamsSetProfile(SetTeamWorkerProfile) -> TeamWorkerProfile;
    /// Changes a team's dispatch policy (團隊檔案 › 調度); `teams.changed` follows.
    "teams.setDispatchPolicy" => TeamsSetDispatchPolicy(SetTeamDispatchPolicy) -> Team;
    /// Sets the kinds of work a role covers; refused for 監工.
    "teams.setRoleKinds" => TeamsSetRoleKinds(SetTeamRoleKinds) -> Team;
    /// The team's suggestion cards: the open ones and those decided in the last 7 days.
    "teams.suggestions" => TeamsSuggestions(TeamTarget) -> Vec<TeamSuggestion>;
    /// Applies or dismisses a suggestion card; its waiting tasks are routed again.
    "teams.actOnSuggestion" => TeamsActOnSuggestion(ActOnTeamSuggestion) -> TeamSuggestion;
    /// The person moves a waiting task to a role or member, pins it, or lets it be routed
    /// again.
    "teams.placeTask" => TeamsPlaceTask(PlaceTeamTask) -> crate::team::TeamJob;
    /// Each goal's integration branch in the team, with its merge queue
    /// (`docs/team-dispatch.md`〈整合分支與合併佇列〉); `teams.integration` keeps it current.
    "teams.integrations" => TeamsIntegrations(TeamTarget) -> Vec<TeamIntegration>;
    /// The person merges a goal's integration branch into the branch its folder is on: refused
    /// while a merge or check runs, when the folder has changes not committed or is on another
    /// branch, and on a conflict. Never pushes.
    "teams.landGoal" => TeamsLandGoal(LandTeamGoal) -> TeamIntegration;
    /// Puts an accepted task's merge back in its goal's queue after a conflict, a failed merge
    /// check or a failure; an open integration task for it is cancelled.
    "teams.retryMerge" => TeamsRetryMerge(TeamJobTarget) -> crate::team::TeamJob;
    /// Each goal of the team that has an acceptance matrix, with its latest results
    /// (`docs/team-dispatch.md`〈驗收矩陣〉); `teams.goalMatrix` keeps it current.
    "teams.goalMatrices" => TeamsGoalMatrices(TeamTarget) -> Vec<TeamGoalMatrix>;
    /// The person replaces a goal's acceptance matrix (no cells removes it): checks of the goal's
    /// project's list, on platforms this computer can run them on.
    "teams.setGoalMatrix" => TeamsSetGoalMatrix(SetTeamGoalMatrix) -> TeamGoalMatrix;
    /// Each worker's record (成績) per model class and kind, weighted by age: one team's
    /// members, or every worker on this computer.
    "teams.outcomes" => TeamsOutcomes(TeamOutcomesQuery) -> Vec<TeamOutcomeStat>;
    /// The chat tabs whose programs the daemon holds, with each role's state; the app asks
    /// first after it starts and after every reconnect.
    "chatHost.list" => ChatHostList(ChatHostQuery) -> Vec<ChatHost>;
    /// Opens a host for a new chat tab; its sessions follow as `terminal.attach` with `host`.
    /// Checks the folder is shared with the account and the number of hosts.
    "chatHost.create" => ChatHostCreate(NewChatHost) -> ChatHost;
    /// Replaces the tab's `record` while the host is still at `revision`.
    "chatHost.update" => ChatHostUpdate(UpdateChatHost) -> ChatHost;
    /// Closes a tab: ends both programs and deletes the host, its `record` and its images.
    "chatHost.end" => ChatHostEnd(ChatHostTarget) -> ();
    /// Keeps an image of a draft or a waiting message with the host.
    "chatHost.putImage" => ChatHostPutImage(PutChatHostImage) -> ChatHostImageAdded;
    "chatHost.image" => ChatHostImageGet(ChatHostImageTarget) -> ChatHostImage;
    "chatHost.dropImage" => ChatHostDropImage(ChatHostImageTarget) -> ();
    /// Phone remote control: the switch, the relay connection, the paired phones and the
    /// pairing under way. `remote.changed` keeps it current.
    "remote.status" => RemoteStatusGet(()) -> RemoteStatus;
    /// Turns the `phoneRemote` preference on or off; pairings stay either way.
    "remote.setEnabled" => RemoteSetEnabled(SetRemoteEnabled) -> RemoteStatus;
    /// Connects again at once after `replaced`, `retrying` or `keychainFailed`; otherwise does
    /// nothing.
    "remote.reconnect" => RemoteReconnect(()) -> ();
    /// Starts adding a phone with a fresh QR code, replacing any pairing under way.
    "remote.pairBegin" => RemotePairBegin(()) -> PairingQr;
    /// Ends the pairing under way, refusing a phone that asked; nothing happens without one.
    "remote.pairCancel" => RemotePairCancel(()) -> ();
    /// Allows or refuses the phone that asked to pair; only the app's windows may.
    "remote.pairAnswer" => RemotePairAnswer(AnswerPairing) -> PairingView;
    /// Renames a phone here or changes its switches; its next request follows them.
    "remote.phoneSet" => RemotePhoneSet(UpdatePairedPhone) -> PairedPhone;
    /// Forgets a phone, and with `signOut` has the server sign it out everywhere.
    "remote.phoneRemove" => RemotePhoneRemove(RemovePairedPhone) -> PairedPhoneRemoved;
    /// What a phone did here lately, newest first.
    "remote.activity" => RemoteActivityList(RemoteActivityQuery) -> Vec<RemoteActivity>;
    /// The chat contract's versions and what this client may do, and which engine new tabs
    /// start on (`docs/daemon-chat/stage2.md`). The rest of `chat.*` is checked against it.
    "chat.hello" => ChatGreet(chat::ChatHello) -> ChatHelloAnswer;
    /// Every open conversation, and a page of the recent ones.
    "chat.list" => ChatList(chat::ChatListQuery) -> chat::ChatListPage;
    /// Older items, from memory and then from Claude Code's record.
    "chat.items" => ChatItems(chat::ChatItemsQuery) -> chat::ChatItemsPage;
    "chat.itemText" => ChatItemText(chat::ItemTextQuery) -> chat::ItemTextPage;
    "chat.image" => ChatImageGet(chat::ChatImageQuery) -> chat::ChatImageChunk;
    /// An image for a later `send` or `chat.start`, whole or (with `imageParts`) in parts.
    "chat.addImage" => ChatAddImage(chat::AddChatImage) -> chat::ChatImageAdded;
    /// A new conversation, or a saved one taken up; with `host`, in that chat tab.
    "chat.start" => ChatStart(chat::StartChat) -> chat::ChatStarted;
    /// One thing a viewer asks of a conversation, once per `key`.
    "chat.command" => ChatCommandSend(chat::ChatCommand) -> chat::ChatCommandResult;
    "chat.seen" => ChatSeen(chat::MarkChatSeen) -> ();
    /// What only the desktop shows of a conversation (`gui` clients only).
    "chat.desktop" => ChatDesktopGet(ChatDesktopQuery) -> chat::ChatDesktop;
    "chat.desktopCommand" => ChatDesktopCommandSend(chat::desktop::ChatDesktopCommand) -> ();
    /// One question for the conversation's bridge, answered in its own lines (`gui` only).
    "chat.ask" => ChatAsk(AskChat) -> ChatAskAnswer;
    /// The tasks each live conversation of one account runs now, those with any (`gui` only);
    /// `chat.tasks` tells the changes.
    "chat.runningTasks" => ChatRunningTasksGet(RunningTasksQuery) -> Vec<ChatRunningTasks>;
    /// Drops a notice the person has seen; the phone stays as it is.
    "remote.noticeDismiss" => RemoteNoticeDismiss(PhoneNoticeTarget) -> ();
    /// Has the server sign out the phone a notice names, removing it here first if it is
    /// paired; the notice stays while the server has not.
    "remote.phoneSignOut" => RemotePhoneSignOut(PhoneNoticeTarget) -> PairedPhoneRemoved;
}

methods! {
    #[allow(
        clippy::large_enum_variant,
        reason = "decoded once per stream connection and consumed at once"
    )]
    StreamCall: Streaming, STREAM_METHODS;
    /// With `host`, the daemon holds the session for that chat host: leaving no longer ends it.
    "terminal.attach" => TerminalAttach(AttachTerminal) -> Attached;
    /// Watches a held session again: a replay of what it kept, then live output. Never
    /// starts the account.
    "chatHost.attach" => ChatHostAttach(AttachChatHost) -> ChatHostAttached;
    "logs.tail" => LogsTail(TailLogs) -> Tailing;
    /// Bytes to and from the account's SSH server. `ssh_access_disabled` unless turned on,
    /// `instance_not_running` unless the account runs; never starts it.
    "ssh.connect" => SshConnect(ConnectSsh) -> SshConnected;
    /// Claude Desktop in the account's Linux: starts the account and installs Claude Desktop
    /// when needed, then carries its windows (`cm-desktop-wire`) as DATA frames both ways.
    "desktop.open" => DesktopOpen(OpenDesktopApp) -> DesktopAppOpened;
    /// A login shell on a registered SSH server, for the app's terminal.
    "sshServer.terminal" => SshServerTerminal(OpenSshTerminal) -> SshTerminalOpened;
    /// The MCP tools a task's agent on this computer reaches its main account with, as bytes;
    /// only with the run's token, while the run lasts.
    "team.taskTools" => TeamTaskToolsStream(TeamTaskTools) -> TeamTaskToolsOpened;
    /// One window place watching one conversation: its snapshot or the events it missed, then
    /// everything new (`chat::ChatWatchEvent`). `gui` clients only.
    "chat.watch" => ChatWatch(WatchChat) -> ChatWatching;
}

/// Whether `method` must be the only request on its connection.
pub fn is_stream_method(method: &str) -> bool {
    STREAM_METHODS.contains(&method)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn method_names_are_unique_and_follow_noun_dot_verb() {
        let mut names: Vec<&str> = METHODS.iter().chain(STREAM_METHODS).copied().collect();
        for name in &names {
            let (noun, verb) = name.rsplit_once('.').unwrap();
            assert!(
                noun.split('.').all(|part| {
                    part.starts_with(|c: char| c.is_ascii_lowercase())
                        && part.bytes().all(|b| b.is_ascii_alphabetic())
                }),
                "{name}"
            );
            assert!(verb.bytes().all(|b| b.is_ascii_alphabetic()), "{name}");
        }
        let total = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), total);
    }

    #[test]
    fn decodes_typed_parameters() {
        let call = Call::decode(
            "instance.start",
            json!({"instance": "claude2", "wait": true}),
        )
        .unwrap();
        let Call::InstanceStart(params) = call else {
            panic!("decoded the wrong method");
        };
        assert_eq!(params.instance, "claude2");
        assert!(params.wait);
        assert!(matches!(
            Call::decode("system.status", Value::Null),
            Ok(Call::SystemStatus(()))
        ));
    }

    #[test]
    fn ssh_access_methods_decode_on_their_own_kind_of_connection() {
        assert!(matches!(
            Call::decode("ssh.list", Value::Null),
            Ok(Call::SshList(()))
        ));
        for method in ["ssh.enable", "ssh.disable", "ssh.test"] {
            let call = Call::decode(method, json!({"instance": "claude2"})).unwrap();
            assert_eq!(call.name(), method);
            assert!(Call::decode(method, Value::Null).is_err(), "{method}");
        }
        let StreamCall::SshConnect(params) =
            StreamCall::decode("ssh.connect", json!({"instance": "claude2"})).unwrap()
        else {
            panic!("decoded the wrong method");
        };
        assert_eq!(params.instance, "claude2");
        assert!(matches!(
            Call::decode("ssh.connect", json!({"instance": "claude2"})),
            Err(DecodeError::UnknownMethod(_))
        ));
        assert!(matches!(
            StreamCall::decode("ssh.enable", json!({"instance": "claude2"})),
            Err(DecodeError::UnknownMethod(_))
        ));
    }

    #[test]
    fn chat_host_methods_decode_on_their_own_kind_of_connection() {
        let unary = [
            ("chatHost.list", json!({})),
            (
                "chatHost.create",
                json!({"instance": "work", "cwd": "/Users/me/app", "record": {"v": 1}}),
            ),
            (
                "chatHost.update",
                json!({"host": "h1", "record": {"v": 1}, "revision": 2}),
            ),
            ("chatHost.end", json!({"host": "h1"})),
            ("chatHost.putImage", json!({"host": "h1", "data": "iVBO"})),
            ("chatHost.image", json!({"host": "h1", "image": "i1"})),
            ("chatHost.dropImage", json!({"host": "h1", "image": "i1"})),
        ];
        for (method, params) in unary {
            let call = Call::decode(method, params).unwrap();
            assert_eq!(call.name(), method);
            assert!(!is_stream_method(method), "{method}");
        }
        let StreamCall::ChatHostAttach(params) = StreamCall::decode(
            "chatHost.attach",
            json!({"host": "h1", "role": "terminal", "after": 7}),
        )
        .unwrap() else {
            panic!("decoded the wrong method");
        };
        assert_eq!(params.after, Some(7));
        assert!(is_stream_method(ChatHostAttach::NAME));
        let StreamCall::TerminalAttach(params) = StreamCall::decode(
            "terminal.attach",
            json!({
                "instance": "work",
                "program": {"claude": {"args": []}},
                "cwd": "/Users/me/app",
                "host": {"id": "h1", "role": "terminal"},
            }),
        )
        .unwrap() else {
            panic!("decoded the wrong method");
        };
        assert_eq!(params.session.instance, "work");
        assert_eq!(params.host.map(|host| host.id).as_deref(), Some("h1"));
    }

    #[test]
    fn remote_methods_decode_on_request_connections() {
        let cases = [
            ("remote.status", Value::Null),
            ("remote.setEnabled", json!({"enabled": true})),
            ("remote.reconnect", Value::Null),
            ("remote.pairBegin", Value::Null),
            ("remote.pairCancel", Value::Null),
            ("remote.pairAnswer", json!({"allow": true})),
            (
                "remote.phoneSet",
                json!({"phone": "p1", "canUseFullAccess": true}),
            ),
            (
                "remote.phoneRemove",
                json!({"phone": "p1", "signOut": false}),
            ),
            ("remote.activity", json!({"phone": "p1", "limit": 20})),
            ("remote.noticeDismiss", json!({"device": "d1"})),
            ("remote.phoneSignOut", json!({"device": "d1"})),
        ];
        for (method, params) in cases {
            let call = Call::decode(method, params).unwrap();
            assert_eq!(call.name(), method);
            assert!(!is_stream_method(method), "{method}");
        }
        let Call::RemotePhoneSet(params) = Call::decode(
            "remote.phoneSet",
            json!({"phone": "p1", "name": "Work phone"}),
        )
        .unwrap() else {
            panic!("decoded the wrong method");
        };
        assert_eq!(params.can_answer, None);
        assert!(Call::decode("remote.pairAnswer", Value::Null).is_err());
        let Call::RemotePhoneRemove(removed) =
            Call::decode("remote.phoneRemove", json!({"phone": "p1"})).unwrap()
        else {
            panic!("decoded the wrong method");
        };
        assert!(
            removed.sign_out,
            "a removed phone signs out unless asked not to"
        );
        let extra = json!({"device": "d1", "phone": "p1"});
        assert!(Call::decode("remote.phoneSignOut", extra).is_err());
    }

    #[test]
    fn chat_methods_decode_on_their_own_kind_of_connection() {
        let chat = json!({
            "instance": "0194e3a0-0000-7000-8000-000000000001",
            "session": "33333333-2222-4333-8444-555555555555",
        });
        let unary = [
            (
                "chat.hello",
                json!({"protocol": 1, "capabilities": ["images"]}),
            ),
            ("chat.list", json!({})),
            ("chat.items", json!({"chat": chat, "cursor": "o5"})),
            ("chat.itemText", json!({"chat": chat, "item": "a-1"})),
            ("chat.image", json!({"chat": chat, "image": "img-1"})),
            (
                "chat.addImage",
                json!({"instance": chat["instance"], "data": "iVBO"}),
            ),
            (
                "chat.start",
                json!({"instance": chat["instance"], "folder": "/w", "key": "s-1", "host": "h1"}),
            ),
            (
                "chat.command",
                json!({"chat": chat, "key": "k-1", "action": {"kind": "stop"}, "viewer": "main:tab"}),
            ),
            ("chat.seen", json!({"chat": chat})),
            ("chat.desktop", json!({"chat": chat})),
            (
                "chat.desktopCommand",
                json!({"chat": chat, "key": "d-1", "action": {"kind": "refresh", "what": "usage"}}),
            ),
            (
                "chat.ask",
                json!({"chat": chat, "question": {"type": "repo_info"}}),
            ),
            ("chat.runningTasks", json!({"instance": chat["instance"]})),
        ];
        for (method, params) in unary {
            let call = Call::decode(method, params.clone())
                .unwrap_or_else(|error| panic!("{method}: {error:?}"));
            assert_eq!(call.name(), method);
            assert!(!is_stream_method(method), "{method}");
            assert!(StreamCall::decode(method, params).is_err(), "{method}");
        }
        assert!(
            Call::decode(
                "chat.command",
                json!({"chat": chat, "key": "k", "action": {"kind": "stop"}, "x": 1})
            )
            .is_err()
        );
        let StreamCall::ChatWatch(params) = StreamCall::decode(
            "chat.watch",
            json!({"chat": chat, "after": 4, "viewer": {"window": "main", "place": "preview"}}),
        )
        .unwrap() else {
            panic!("decoded the wrong method");
        };
        assert_eq!(params.after, Some(4));
        assert!(is_stream_method(ChatWatch::NAME));
        assert!(matches!(
            Call::decode("chat.watch", json!({})),
            Err(DecodeError::UnknownMethod(_))
        ));
    }

    #[test]
    fn reports_unknown_methods_and_bad_parameters() {
        assert!(matches!(
            Call::decode("instance.explode", Value::Null),
            Err(DecodeError::UnknownMethod(_))
        ));
        assert!(matches!(
            Call::decode("instance.start", json!({"wait": true})),
            Err(DecodeError::Params {
                method: "instance.start",
                ..
            })
        ));
        assert!(Call::decode("terminal.attach", Value::Null).is_err());
        assert!(is_stream_method(TerminalAttach::NAME));
        assert!(is_stream_method(LogsTail::NAME));
        assert!(is_stream_method(SshConnect::NAME));
        assert!(!is_stream_method(SshEnable::NAME));
        assert!(!is_stream_method(InstanceList::NAME));
    }
}
