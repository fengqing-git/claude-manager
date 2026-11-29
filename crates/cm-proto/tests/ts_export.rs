//! Generates TypeScript bindings for every wire type.
//!
//! Run with an output directory to write the files:
//! `TS_RS_EXPORT_DIR=/path/to/bindings cargo test -p cm-proto --features ts --test ts_export`
//! Without `TS_RS_EXPORT_DIR` the bindings are generated in memory only.
#![cfg(feature = "ts")]

use cm_proto::{
    AcceptTeamTask, CreateTeamTasks, EndTeamRest, MoveTeamTask, ReassignTeamTask, SendBackTeamTask,
    SetTeamFactory, TeamAcceptance, TeamAcceptanceReason, TeamAcceptanceState, TeamAttempt,
    TeamAttemptCause, TeamCancelled, TeamCreated, TeamEligibility, TeamHistoryEntry,
    TeamJobHistory, TeamNewTask, TeamPriority, TeamReassigned, TeamRestReason, TeamRetry,
    TeamReview, TeamTokens, TeamVerdict, TeamWaitReason, TeamWaiting, TeamWatching, TeamWorker,
    TeamWorkerKind, TeamWorkerRest, UpdateTeamTask,
};
use cm_proto::{
    AccountArchiveCreated, AccountArchiveImported, AccountArchiveProgress, AccountArchiveSummary,
    ArchiveOperation, ArchiveOperationTarget, ArchiveStage, BrowserLeftOut, CreateAccountArchive,
    OpenAccountArchive,
};
use cm_proto::{
    AddFolder, ApiError, AttachParams, Attached, AuthStatus, BackupCreated, BackupSummary, Check,
    CheckFolder, ClientHello, ComponentInfo, ComponentTarget, CreateBackup, DeleteInstance,
    DraftProxy, Event, FolderCheck, FolderTarget, InstallComponent, InstallShortcuts,
    InstanceStatus, InstanceTarget, InstanceView, LoginTarget, NewInstance, NewProxy, OpenBackup,
    PreferencesPatch, ProxyCheck, ProxyLink, ProxyLinkPreview, ProxyTarget, RegisterAccount,
    Request, Response, RestoreReport, SendAuthCode, ServerHello, SetAvatar, SetFolderAccess,
    ShortcutStatus, ShutdownParams, SignIn, SignInOptions, Snapshot, StartInstance, StopAll,
    StopInstance, StreamCommand, StreamEvent, SubscribeParams, SystemStatus, TailLogs, Tailing,
    UpdateInstance, UpdateProfile, UpdateProxy,
};
use cm_proto::{
    AddTeamImage, SteerTeamJob, TeamDeliveryState, TeamImage, TeamImageAdded, TeamInput,
    TeamJobEvent, TeamJobEvents, TeamJobItem, TeamOutputStream, TeamSpeaker, TeamSteerWhen,
    TeamSteered, TeamTodo, TeamTodoStatus, TeamTranscript, TeamTranscriptQuery,
};
use cm_proto::{
    AdoptTeamJob, TeamNotification, TeamNotificationKind, TeamNotified, TeamTaskTools,
    TeamTaskToolsOpened,
};
use cm_proto::{
    AgentCli, AgentModel, AgentOptions, AgentOptionsQuery, CleanTeamJob, DetectedHostAgent,
    HostAgent, HostAgentKind, HostAgentTarget, NewHostAgent, ReplyToTeamJob, SetTeam,
    TeamChangedFile, TeamJob, TeamJobReport, TeamJobState, TeamJobTarget, TeamNoteKind,
    TeamSettings, UpdateHostAgent,
};
use cm_proto::{AnswerTeamQuestion, TeamAnswer, TeamQuestion, TeamQuestionKind, TeamQuestionTo};
use cm_proto::{ArrangeProjects, ConversationIndex, ConversationIndexChanged, LinkConversation};
use cm_proto::{
    BrowserLink, IdentityProvider, LinkedIdentity, Passkey, PasskeyTarget, SignInMethods,
    StartWebSignIn, WebSignIn, WebSignInMethod, WebSignInProblem, WebSignInState,
};
use cm_proto::{
    BrowserLocalService, BrowserLocalServicesQuery, RemoveBrowserLocalService,
    SetBrowserLocalService,
};
use cm_proto::{BrowserState, BrowserStatus, BrowserUnavailableReason, OpenBrowser};
use cm_proto::{ClaudeInstructions, SetClaudeInstructions};
use cm_proto::{ConnectSsh, SshAccess, SshAccessTest, SshConnected};
use cm_proto::{
    ConversationDeleted, ConversationLabels, ConversationOrigin, ConversationOriginsQuery,
    ConversationSyncStatus, ConversationTarget, DeleteConversation, OpenConversation,
    PinConversation, RenameConversation,
};
use cm_proto::{DeleteTeamJobs, TeamDeleteReason, TeamDeleteRefusal, TeamDeleted, TeamWorkLoss};
use cm_proto::{DesktopAppOpened, DesktopInstallProgress, OpenDesktopApp};
use cm_proto::{DiskUsage, ResetParams, SetFolderReadOnly, SetupProgress};
use cm_proto::{
    DraftSshServer, ImportSshHost, ImportSshServers, InstallSshKey, NewSshServer, OpenSshTerminal,
    SetSshServerAccess, SshAuth, SshAuthInput, SshConfigHost, SshConfigKeyState, SshForward,
    SshForwardTarget, SshHostKey, SshHostKeyStatus, SshImportResult, SshKeyInfo, SshKeyOrigin,
    SshPresentedHostKey, SshRoute, SshServer, SshServerActivity, SshServerTarget,
    SshTerminalOpened, SshTestResult, TestSshServer, UpdateSshServer,
};
use cm_proto::{GuardItem, GuardTarget};
use cm_proto::{HostControlStatus, McpServerTarget, McpServers, NewMcpServer, SetMcpEnabled};
use cm_proto::{InstanceUsage, LinuxUsage, UsageQuery};
use cm_proto::{NewPortForward, PortForward, PortForwardTarget, PortInterface, UpdatePortForward};
use cm_proto::{
    SetTeamProject, SetTeamReviewPolicy, SetTeamRisk, TeamCheck, TeamCheckAction, TeamCheckOutcome,
    TeamProject, TeamProjectsQuery, TeamReviewPolicy, TeamRisk,
};
use cm_proto::{UpdateFile, UpdateStatus};
use ts_rs::{Config, TS};

fn export<T: TS + 'static>(config: &Config, write: bool) {
    if write {
        T::export_all(config).unwrap_or_else(|error| panic!("{}: {error}", T::name(config)));
    } else {
        T::export_to_string(config).unwrap_or_else(|error| panic!("{}: {error}", T::name(config)));
    }
}

#[test]
fn exports_typescript_bindings() {
    let config = Config::from_env();
    let write = std::env::var_os("TS_RS_EXPORT_DIR").is_some();
    export::<ClientHello>(&config, write);
    export::<ServerHello>(&config, write);
    export::<Request>(&config, write);
    export::<Response>(&config, write);
    export::<ApiError>(&config, write);
    export::<Event>(&config, write);
    export::<Snapshot>(&config, write);
    export::<BrowserState>(&config, write);
    export::<BrowserStatus>(&config, write);
    export::<BrowserUnavailableReason>(&config, write);
    export::<OpenBrowser>(&config, write);
    export::<cm_proto::ClaudeLaunchOption>(&config, write);
    export::<cm_proto::ClaudeExtensionStatus>(&config, write);
    export::<BrowserLocalService>(&config, write);
    export::<BrowserLocalServicesQuery>(&config, write);
    export::<SetBrowserLocalService>(&config, write);
    export::<ClaudeInstructions>(&config, write);
    export::<SetClaudeInstructions>(&config, write);
    export::<RemoveBrowserLocalService>(&config, write);
    export::<SystemStatus>(&config, write);
    export::<InstanceView>(&config, write);
    export::<cm_proto::DeliveryUpdate>(&config, write);
    export::<cm_proto::DeliveryState>(&config, write);
    export::<cm_proto::PrepareFeedback>(&config, write);
    export::<cm_proto::FeedbackDraft>(&config, write);
    export::<cm_proto::AddFeedbackImage>(&config, write);
    export::<cm_proto::FeedbackImage>(&config, write);
    export::<cm_proto::FeedbackImageTarget>(&config, write);
    export::<cm_proto::FeedbackTarget>(&config, write);
    export::<cm_proto::SubmitFeedback>(&config, write);
    export::<cm_proto::FeedbackReceipt>(&config, write);
    export::<cm_proto::FeedbackProgress>(&config, write);
    export::<cm_proto::ClaudeFeedbackSummary>(&config, write);
    export::<cm_proto::SharePage>(&config, write);
    export::<cm_proto::SharePageStatus>(&config, write);
    export::<cm_proto::SharePages>(&config, write);
    export::<cm_proto::SharePageUsage>(&config, write);
    export::<cm_proto::SharePageTarget>(&config, write);
    export::<cm_proto::SetSharePageEnabled>(&config, write);
    export::<cm_proto::SetSharePageExpiry>(&config, write);
    export::<cm_proto::ClaudeFeedback>(&config, write);
    export::<cm_proto::ClaudeFeedbackImage>(&config, write);
    export::<cm_proto::ClaudeFeedbackTarget>(&config, write);
    export::<cm_proto::SetInstanceAvatar>(&config, write);
    export::<cm_proto::AvatarCrop>(&config, write);
    export::<cm_proto::InstanceAvatar>(&config, write);
    export::<cm_model::PresetSummary>(&config, write);
    export::<cm_model::HardwareProfile>(&config, write);
    export::<cm_model::HardwareEdit>(&config, write);
    export::<InstanceStatus>(&config, write);
    export::<FolderCheck>(&config, write);
    export::<SubscribeParams>(&config, write);
    export::<ShutdownParams>(&config, write);
    export::<InstanceTarget>(&config, write);
    export::<NewInstance>(&config, write);
    export::<UpdateInstance>(&config, write);
    export::<DeleteInstance>(&config, write);
    export::<StartInstance>(&config, write);
    export::<StopInstance>(&config, write);
    export::<StopAll>(&config, write);
    export::<NewProxy>(&config, write);
    export::<UpdateProxy>(&config, write);
    export::<ProxyTarget>(&config, write);
    export::<AddFolder>(&config, write);
    export::<SetFolderAccess>(&config, write);
    export::<FolderTarget>(&config, write);
    export::<CheckFolder>(&config, write);
    export::<PreferencesPatch>(&config, write);
    export::<cm_proto::SetWallpaper>(&config, write);
    export::<cm_proto::BeginWallpaperUpload>(&config, write);
    export::<cm_proto::WallpaperUpload>(&config, write);
    export::<cm_proto::WallpaperChunk>(&config, write);
    export::<cm_proto::WallpaperQuery>(&config, write);
    export::<cm_proto::Wallpaper>(&config, write);
    export::<AttachParams>(&config, write);
    export::<Attached>(&config, write);
    export::<TailLogs>(&config, write);
    export::<Tailing>(&config, write);
    export::<StreamEvent>(&config, write);
    export::<StreamCommand>(&config, write);
    export::<Check>(&config, write);
    export::<InstallShortcuts>(&config, write);
    export::<ShortcutStatus>(&config, write);
    export::<CreateBackup>(&config, write);
    export::<OpenBackup>(&config, write);
    export::<BackupCreated>(&config, write);
    export::<BackupSummary>(&config, write);
    export::<RestoreReport>(&config, write);
    export::<CreateAccountArchive>(&config, write);
    export::<OpenAccountArchive>(&config, write);
    export::<AccountArchiveSummary>(&config, write);
    export::<AccountArchiveCreated>(&config, write);
    export::<BrowserLeftOut>(&config, write);
    export::<AccountArchiveImported>(&config, write);
    export::<ArchiveOperation>(&config, write);
    export::<ArchiveOperationTarget>(&config, write);
    export::<ArchiveStage>(&config, write);
    export::<AccountArchiveProgress>(&config, write);
    export::<ComponentInfo>(&config, write);
    export::<ComponentTarget>(&config, write);
    export::<DraftProxy>(&config, write);
    export::<ProxyCheck>(&config, write);
    export::<ProxyLink>(&config, write);
    export::<ProxyLinkPreview>(&config, write);
    export::<LoginTarget>(&config, write);
    export::<InstallComponent>(&config, write);
    export::<AuthStatus>(&config, write);
    export::<UpdateStatus>(&config, write);
    export::<UpdateFile>(&config, write);
    export::<SendAuthCode>(&config, write);
    export::<SignInOptions>(&config, write);
    export::<SignInMethods>(&config, write);
    export::<WebSignInMethod>(&config, write);
    export::<StartWebSignIn>(&config, write);
    export::<BrowserLink>(&config, write);
    export::<WebSignIn>(&config, write);
    export::<WebSignInState>(&config, write);
    export::<WebSignInProblem>(&config, write);
    export::<Passkey>(&config, write);
    export::<PasskeyTarget>(&config, write);
    export::<LinkedIdentity>(&config, write);
    export::<IdentityProvider>(&config, write);
    export::<RegisterAccount>(&config, write);
    export::<SignIn>(&config, write);
    export::<UpdateProfile>(&config, write);
    export::<SetAvatar>(&config, write);
    export::<SetFolderReadOnly>(&config, write);
    export::<ResetParams>(&config, write);
    export::<DiskUsage>(&config, write);
    export::<UsageQuery>(&config, write);
    export::<InstanceUsage>(&config, write);
    export::<LinuxUsage>(&config, write);
    export::<SetupProgress>(&config, write);
    export::<GuardItem>(&config, write);
    export::<GuardTarget>(&config, write);
    export::<PortInterface>(&config, write);
    export::<PortForward>(&config, write);
    export::<NewPortForward>(&config, write);
    export::<UpdatePortForward>(&config, write);
    export::<PortForwardTarget>(&config, write);
    export::<McpServers>(&config, write);
    export::<SetMcpEnabled>(&config, write);
    export::<SetTeam>(&config, write);
    export::<TeamJob>(&config, write);
    export::<ConversationTarget>(&config, write);
    export::<OpenConversation>(&config, write);
    export::<ConversationOriginsQuery>(&config, write);
    export::<ConversationOrigin>(&config, write);
    export::<ConversationSyncStatus>(&config, write);
    export::<ConversationLabels>(&config, write);
    export::<ConversationIndex>(&config, write);
    export::<ConversationIndexChanged>(&config, write);
    export::<ArrangeProjects>(&config, write);
    export::<LinkConversation>(&config, write);
    export::<RenameConversation>(&config, write);
    export::<PinConversation>(&config, write);
    export::<DeleteConversation>(&config, write);
    export::<ConversationDeleted>(&config, write);
    export::<TeamJobState>(&config, write);
    export::<TeamJobTarget>(&config, write);
    export::<TeamNoteKind>(&config, write);
    export::<cm_proto::TeamWorktreeQueue>(&config, write);
    export::<cm_proto::TeamWorktreeWait>(&config, write);
    export::<TeamSettings>(&config, write);
    export::<ReplyToTeamJob>(&config, write);
    export::<CleanTeamJob>(&config, write);
    export::<TeamJobReport>(&config, write);
    export::<TeamChangedFile>(&config, write);
    export::<TeamTranscriptQuery>(&config, write);
    export::<TeamTranscript>(&config, write);
    export::<TeamInput>(&config, write);
    export::<TeamJobEvents>(&config, write);
    export::<TeamJobEvent>(&config, write);
    export::<TeamJobItem>(&config, write);
    export::<TeamSpeaker>(&config, write);
    export::<TeamDeliveryState>(&config, write);
    export::<TeamOutputStream>(&config, write);
    export::<TeamTodo>(&config, write);
    export::<TeamTodoStatus>(&config, write);
    export::<TeamImage>(&config, write);
    export::<AddTeamImage>(&config, write);
    export::<TeamImageAdded>(&config, write);
    export::<TeamSteerWhen>(&config, write);
    export::<SteerTeamJob>(&config, write);
    export::<TeamSteered>(&config, write);
    export::<AdoptTeamJob>(&config, write);
    export::<TeamNotification>(&config, write);
    export::<TeamNotificationKind>(&config, write);
    export::<TeamNotified>(&config, write);
    export::<TeamTaskTools>(&config, write);
    export::<TeamTaskToolsOpened>(&config, write);
    export::<DeleteTeamJobs>(&config, write);
    export::<TeamDeleted>(&config, write);
    export::<TeamDeleteRefusal>(&config, write);
    export::<TeamDeleteReason>(&config, write);
    export::<TeamWorkLoss>(&config, write);
    export::<TeamPriority>(&config, write);
    export::<TeamWorkerKind>(&config, write);
    export::<TeamEligibility>(&config, write);
    export::<TeamWaiting>(&config, write);
    export::<TeamWaitReason>(&config, write);
    export::<TeamRestReason>(&config, write);
    export::<TeamWorkerRest>(&config, write);
    export::<cm_proto::TeamQuotaWindow>(&config, write);
    export::<cm_proto::TeamQuotaReading>(&config, write);
    export::<cm_proto::TeamQuotaState>(&config, write);
    export::<cm_proto::TeamAccountQuota>(&config, write);
    export::<cm_proto::TeamHandoverCause>(&config, write);
    export::<TeamNewTask>(&config, write);
    export::<CreateTeamTasks>(&config, write);
    export::<UpdateTeamTask>(&config, write);
    export::<MoveTeamTask>(&config, write);
    export::<AcceptTeamTask>(&config, write);
    export::<SendBackTeamTask>(&config, write);
    export::<AnswerTeamQuestion>(&config, write);
    export::<TeamQuestion>(&config, write);
    export::<TeamQuestionTo>(&config, write);
    export::<TeamQuestionKind>(&config, write);
    export::<TeamAnswer>(&config, write);
    export::<ReassignTeamTask>(&config, write);
    export::<EndTeamRest>(&config, write);
    export::<SetTeamFactory>(&config, write);
    export::<TeamWatching>(&config, write);
    export::<TeamJobHistory>(&config, write);
    export::<TeamHistoryEntry>(&config, write);
    export::<TeamCreated>(&config, write);
    export::<TeamWorker>(&config, write);
    export::<TeamAttemptCause>(&config, write);
    export::<TeamAttempt>(&config, write);
    export::<TeamTokens>(&config, write);
    export::<TeamVerdict>(&config, write);
    export::<TeamReview>(&config, write);
    export::<TeamReassigned>(&config, write);
    export::<TeamRetry>(&config, write);
    export::<TeamCancelled>(&config, write);
    export::<TeamAcceptance>(&config, write);
    export::<TeamAcceptanceState>(&config, write);
    export::<TeamAcceptanceReason>(&config, write);
    export::<TeamProject>(&config, write);
    export::<TeamProjectsQuery>(&config, write);
    export::<SetTeamProject>(&config, write);
    export::<TeamReviewPolicy>(&config, write);
    export::<SetTeamReviewPolicy>(&config, write);
    export::<TeamRisk>(&config, write);
    export::<SetTeamRisk>(&config, write);
    export::<TeamCheck>(&config, write);
    export::<TeamCheckOutcome>(&config, write);
    export::<TeamCheckAction>(&config, write);
    export::<HostAgent>(&config, write);
    export::<HostAgentKind>(&config, write);
    export::<NewHostAgent>(&config, write);
    export::<UpdateHostAgent>(&config, write);
    export::<HostAgentTarget>(&config, write);
    export::<DetectedHostAgent>(&config, write);
    export::<AgentCli>(&config, write);
    export::<AgentModel>(&config, write);
    export::<AgentOptions>(&config, write);
    export::<AgentOptionsQuery>(&config, write);
    export::<cm_proto::Team>(&config, write);
    export::<cm_proto::TeamRules>(&config, write);
    export::<cm_proto::TeamRoleRules>(&config, write);
    export::<cm_proto::TeamRolePreset>(&config, write);
    export::<cm_proto::TeamRoleIcon>(&config, write);
    export::<cm_proto::TeamColor>(&config, write);
    export::<cm_proto::TeamRoleAvatar>(&config, write);
    export::<cm_proto::TeamMemberRef>(&config, write);
    export::<cm_proto::TeamMemberName>(&config, write);
    export::<cm_proto::TeamMember>(&config, write);
    export::<cm_proto::TeamRole>(&config, write);
    export::<cm_proto::TeamTarget>(&config, write);
    export::<cm_proto::NewTeam>(&config, write);
    export::<cm_proto::UpdateTeam>(&config, write);
    export::<cm_proto::DeleteTeam>(&config, write);
    export::<cm_proto::NewTeamRole>(&config, write);
    export::<cm_proto::UpdateTeamRole>(&config, write);
    export::<cm_proto::TeamRoleTarget>(&config, write);
    export::<cm_proto::MoveTeamRole>(&config, write);
    export::<cm_proto::SetTeamRoleImage>(&config, write);
    export::<cm_proto::TeamRoleImage>(&config, write);
    export::<cm_proto::TeamMemberSetting>(&config, write);
    export::<cm_proto::SetTeamMembers>(&config, write);
    export::<cm_proto::TeamMemoryAuthor>(&config, write);
    export::<cm_proto::TeamMemory>(&config, write);
    export::<cm_proto::SetTeamMemory>(&config, write);
    export::<cm_proto::TeamsProject>(&config, write);
    export::<cm_proto::SetTeamsProject>(&config, write);
    export::<cm_proto::TeamsReviewPolicy>(&config, write);
    export::<cm_proto::SetTeamsReviewPolicy>(&config, write);
    export::<cm_proto::TeamGoal>(&config, write);
    export::<cm_proto::TeamGoalState>(&config, write);
    export::<cm_proto::TeamGoalWaiting>(&config, write);
    export::<cm_proto::TeamGoalWaitCause>(&config, write);
    export::<cm_proto::TeamLeadChange>(&config, write);
    export::<cm_proto::StartTeamGoal>(&config, write);
    export::<cm_proto::TeamGoalTarget>(&config, write);
    export::<cm_proto::UpdateTeamGoal>(&config, write);
    export::<cm_proto::TeamActivity>(&config, write);
    export::<cm_proto::TeamActivityWhat>(&config, write);
    export::<cm_proto::TeamActivityQuery>(&config, write);
    export::<cm_proto::TeamActivityPage>(&config, write);
    export::<cm_proto::TeamActivityBatch>(&config, write);
    export::<cm_proto::TeamJobPlace>(&config, write);
    export::<cm_proto::TeamProgressCount>(&config, write);
    export::<cm_proto::CreateTeamRoleTasks>(&config, write);
    export::<cm_proto::TeamWorkerState>(&config, write);
    export::<cm_proto::TeamAssignment>(&config, write);
    export::<cm_proto::TeamWorkerView>(&config, write);
    export::<cm_proto::TeamGoalRef>(&config, write);
    export::<cm_proto::HoldTeamWorker>(&config, write);
    export::<cm_proto::TeamProgressState>(&config, write);
    export::<cm_proto::TeamProgressItem>(&config, write);
    export::<cm_proto::TeamDecision>(&config, write);
    export::<cm_proto::TeamHandoffSource>(&config, write);
    export::<cm_proto::TeamHandoff>(&config, write);
    export::<cm_proto::TeamExecutor>(&config, write);
    export::<cm_proto::TeamHandoffView>(&config, write);
    export::<cm_proto::TeamRelatedTask>(&config, write);
    export::<cm_proto::TeamRelated>(&config, write);
    export::<cm_proto::WorkKind>(&config, write);
    export::<cm_proto::TaskSize>(&config, write);
    export::<cm_proto::TaskPlatform>(&config, write);
    export::<cm_proto::WorkPlatform>(&config, write);
    export::<cm_proto::CostTier>(&config, write);
    export::<cm_proto::CostPreference>(&config, write);
    export::<cm_proto::CrossReview>(&config, write);
    export::<cm_proto::WorkerEngine>(&config, write);
    export::<cm_proto::TeamDispatchPolicy>(&config, write);
    export::<cm_proto::SetTeamDispatchPolicy>(&config, write);
    export::<cm_proto::SetTeamRoleKinds>(&config, write);
    export::<cm_proto::TeamWork>(&config, write);
    export::<cm_proto::TeamFallbackStep>(&config, write);
    export::<cm_proto::TeamPlacementFactor>(&config, write);
    export::<cm_proto::TeamPlacement>(&config, write);
    export::<cm_proto::PlaceTeamTask>(&config, write);
    export::<cm_proto::ProfileClass>(&config, write);
    export::<cm_proto::TeamProfileCustom>(&config, write);
    export::<cm_proto::TeamWorkerProfile>(&config, write);
    export::<cm_proto::SetTeamWorkerProfile>(&config, write);
    export::<cm_proto::TeamQuotaBasis>(&config, write);
    export::<cm_proto::TeamQuotaEstimate>(&config, write);
    export::<cm_proto::TeamSuggestionAction>(&config, write);
    export::<cm_proto::TeamSuggestionState>(&config, write);
    export::<cm_proto::TeamSuggestion>(&config, write);
    export::<cm_proto::ActOnTeamSuggestion>(&config, write);
    export::<cm_proto::TeamCheckWhen>(&config, write);
    export::<cm_proto::TeamCheckDef>(&config, write);
    export::<cm_proto::TeamIntegration>(&config, write);
    export::<cm_proto::TeamIntegrationState>(&config, write);
    export::<cm_proto::TeamIntegrationProblem>(&config, write);
    export::<cm_proto::TeamMergeItem>(&config, write);
    export::<cm_proto::TeamMergeState>(&config, write);
    export::<cm_proto::TeamIntegrationCheck>(&config, write);
    export::<cm_proto::TeamCheckResult>(&config, write);
    export::<cm_proto::TeamLanding>(&config, write);
    export::<cm_proto::LandTeamGoal>(&config, write);
    export::<cm_proto::TeamIntegrates>(&config, write);
    export::<cm_proto::TeamIntegrateCause>(&config, write);
    export::<cm_proto::TeamMergeRecord>(&config, write);
    export::<cm_proto::TeamReviewVerdict>(&config, write);
    export::<cm_proto::TeamReviewFinding>(&config, write);
    export::<cm_proto::TeamReviewLink>(&config, write);
    export::<cm_proto::TeamReviewTarget>(&config, write);
    export::<cm_proto::TeamCrossReviewOutcome>(&config, write);
    export::<cm_proto::TeamCrossReview>(&config, write);
    export::<cm_proto::TeamReviewVerdictInput>(&config, write);
    export::<cm_proto::TeamEscalation>(&config, write);
    export::<cm_proto::TeamEscalated>(&config, write);
    export::<cm_proto::TeamJobFlow>(&config, write);
    export::<cm_proto::TeamMatrixCell>(&config, write);
    export::<cm_proto::TeamMatrixResult>(&config, write);
    export::<cm_proto::TeamGoalMatrix>(&config, write);
    export::<cm_proto::SetTeamGoalMatrix>(&config, write);
    export::<cm_proto::TeamOutcomeStat>(&config, write);
    export::<cm_proto::TeamOutcomesQuery>(&config, write);
    export::<HostControlStatus>(&config, write);
    export::<NewMcpServer>(&config, write);
    export::<McpServerTarget>(&config, write);
    export::<SshAccess>(&config, write);
    export::<SshAccessTest>(&config, write);
    export::<ConnectSsh>(&config, write);
    export::<SshServer>(&config, write);
    export::<SshAuth>(&config, write);
    export::<SshKeyInfo>(&config, write);
    export::<SshKeyOrigin>(&config, write);
    export::<SshRoute>(&config, write);
    export::<SshHostKey>(&config, write);
    export::<SshAuthInput>(&config, write);
    export::<NewSshServer>(&config, write);
    export::<UpdateSshServer>(&config, write);
    export::<SshServerTarget>(&config, write);
    export::<SetSshServerAccess>(&config, write);
    export::<DraftSshServer>(&config, write);
    export::<TestSshServer>(&config, write);
    export::<SshHostKeyStatus>(&config, write);
    export::<SshPresentedHostKey>(&config, write);
    export::<SshTestResult>(&config, write);
    export::<InstallSshKey>(&config, write);
    export::<SshConfigKeyState>(&config, write);
    export::<SshConfigHost>(&config, write);
    export::<ImportSshHost>(&config, write);
    export::<ImportSshServers>(&config, write);
    export::<SshImportResult>(&config, write);
    export::<SshForward>(&config, write);
    export::<SshServerActivity>(&config, write);
    export::<SshForwardTarget>(&config, write);
    export::<OpenSshTerminal>(&config, write);
    export::<SshTerminalOpened>(&config, write);
    export::<SshConnected>(&config, write);
    export::<OpenDesktopApp>(&config, write);
    export::<DesktopAppOpened>(&config, write);
    export::<DesktopInstallProgress>(&config, write);
    export::<cm_proto::ChatHost>(&config, write);
    export::<cm_proto::ChatHostQuery>(&config, write);
    export::<cm_proto::NewChatHost>(&config, write);
    export::<cm_proto::UpdateChatHost>(&config, write);
    export::<cm_proto::ChatHostTarget>(&config, write);
    export::<cm_proto::PutChatHostImage>(&config, write);
    export::<cm_proto::ChatHostImageAdded>(&config, write);
    export::<cm_proto::ChatHostImageTarget>(&config, write);
    export::<cm_proto::ChatHostImage>(&config, write);
    export::<cm_proto::AttachTerminal>(&config, write);
    export::<cm_proto::AttachChatHost>(&config, write);
    export::<cm_proto::ChatHostAttached>(&config, write);
    export::<cm_proto::RemoteStatus>(&config, write);
    export::<cm_proto::RemoteLink>(&config, write);
    export::<cm_proto::RemoteLinkState>(&config, write);
    export::<cm_proto::RemoteLinkReason>(&config, write);
    export::<cm_proto::PhoneNotice>(&config, write);
    export::<cm_proto::PhoneNoticeKind>(&config, write);
    export::<cm_proto::PhoneNoticeTarget>(&config, write);
    export::<cm_proto::PairedPhone>(&config, write);
    export::<cm_proto::PhoneName>(&config, write);
    export::<cm_proto::PhonePlatform>(&config, write);
    export::<cm_proto::PairingView>(&config, write);
    export::<cm_proto::PairingQr>(&config, write);
    export::<cm_proto::PairingQrText>(&config, write);
    export::<cm_proto::SetRemoteEnabled>(&config, write);
    export::<cm_proto::AnswerPairing>(&config, write);
    export::<cm_proto::UpdatePairedPhone>(&config, write);
    export::<cm_proto::RemovePairedPhone>(&config, write);
    export::<cm_proto::PairedPhoneRemoved>(&config, write);
    export::<cm_proto::RemoteActivityQuery>(&config, write);
    export::<cm_proto::RemoteActivity>(&config, write);
    export::<cm_proto::RemoteAction>(&config, write);
    export::<cm_proto::RemoteOutcome>(&config, write);
    export::<cm_proto::chat::ChatHello>(&config, write);
    export::<cm_proto::ChatHelloAnswer>(&config, write);
    export::<cm_proto::chat::ChatListQuery>(&config, write);
    export::<cm_proto::chat::ChatListPage>(&config, write);
    export::<cm_proto::chat::ChatListChanged>(&config, write);
    export::<cm_proto::chat::ChatItemsQuery>(&config, write);
    export::<cm_proto::chat::ChatItemsPage>(&config, write);
    export::<cm_proto::chat::ItemTextQuery>(&config, write);
    export::<cm_proto::chat::ItemTextPage>(&config, write);
    export::<cm_proto::chat::ChatImageQuery>(&config, write);
    export::<cm_proto::chat::ChatImageChunk>(&config, write);
    export::<cm_proto::chat::AddChatImage>(&config, write);
    export::<cm_proto::chat::ChatImageAdded>(&config, write);
    export::<cm_proto::chat::StartChat>(&config, write);
    export::<cm_proto::chat::ChatStarted>(&config, write);
    export::<cm_proto::chat::ChatCommand>(&config, write);
    export::<cm_proto::chat::ChatCommandResult>(&config, write);
    export::<cm_proto::chat::MarkChatSeen>(&config, write);
    export::<cm_proto::chat::OpenChat>(&config, write);
    export::<cm_proto::chat::CloseChat>(&config, write);
    export::<cm_proto::WatchChat>(&config, write);
    export::<cm_proto::ChatWatching>(&config, write);
    export::<cm_proto::ChatWatchEvent>(&config, write);
    export::<cm_proto::chat::ChatDesktop>(&config, write);
    export::<cm_proto::ChatDesktopQuery>(&config, write);
    export::<cm_proto::chat_desktop::ChatDesktopCommand>(&config, write);
    export::<cm_proto::AskChat>(&config, write);
    export::<cm_proto::ChatAskAnswer>(&config, write);
    export::<cm_proto::RunningTasksQuery>(&config, write);
    export::<cm_proto::ChatRunningTasks>(&config, write);
    export::<cm_proto::chat_tasks::DesktopRunningTask>(&config, write);
}
