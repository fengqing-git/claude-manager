//! IPC framing, methods, events, and error codes shared by the daemon and its clients.
//!
//! A connection starts with a handshake ([`ClientHello`] / [`ServerHello`]). After that it is
//! either a request connection ([`Request`], [`Response`], and [`Event`]s once subscribed) or,
//! when its first request is a [`method::Streaming`] method, a stream ([`StreamEvent`],
//! [`StreamCommand`], and raw DATA frames).

mod account_archive;
mod auth;
mod avatar;
mod backup;
mod browser;
mod browser_local_service;
pub mod catalog;
pub mod chat;
pub mod chat_desktop;
mod chat_host;
pub mod chat_tasks;
mod claude_choices;
mod claude_launch;
mod components;
mod conversation_index;
mod conversations;
mod delivery;
mod desktop_app;
mod disk;
mod doctor;
mod error;
mod event;
mod feedback;
mod frame;
mod guard;
mod handshake;
mod instructions;
mod login;
mod mcp;
mod message;
pub mod method;
mod params;
mod port_forward;
mod proxy;
mod remote;
mod share_page;
mod shortcuts;
mod ssh_access;
mod ssh_server;
mod status;
mod stream;
mod team;
mod team_checks;
mod team_live;
mod team_notify;
mod team_orders;
mod team_questions;
mod team_quota;
mod teams;
mod teams_checks;
mod teams_dispatch;
mod teams_goals;
mod teams_integration;
mod teams_matrix;
mod teams_outcomes;
mod teams_profiles;
mod teams_review;
mod teams_suggestions;
mod teams_work;
mod traffic;
mod update;
mod usage;
mod view;
mod wallpaper;
mod web_sign_in;

pub use account_archive::{
    AccountArchiveCreated, AccountArchiveImported, AccountArchiveProgress, AccountArchiveSummary,
    ArchiveOperation, ArchiveOperationTarget, ArchiveStage, BrowserLeftOut, CreateAccountArchive,
    OpenAccountArchive,
};
pub use auth::{
    Announcement, AnnouncementLevel, AuthPurpose, AuthState, AuthStatus, AuthUser, RegisterAccount,
    SendAuthCode, ServerInfo, SetAvatar, SignIn, SignInOptions, UpdateProfile,
};
pub use avatar::{
    AVATAR_SIZE, AvatarCrop, InstanceAvatar, MAX_AVATAR_INPUT_BYTES, SetInstanceAvatar,
};
pub use backup::{
    BackupAccount, BackupCreated, BackupSummary, CreateBackup, OpenBackup, RestoreReport,
    RestoredAccount, RestoredFolder, RestoredFolderState, RestoredProxy,
};
pub use browser::{BrowserState, BrowserStatus, BrowserUnavailableReason, OpenBrowser};
pub use browser_local_service::{
    BrowserLocalService, BrowserLocalServicesQuery, RemoveBrowserLocalService,
    SetBrowserLocalService,
};
pub use chat::{
    ChatEngineSwitch, ChatHelloAnswer, ChatWatchEvent, ChatWatching, DesktopViewer,
    MAX_WINDOW_CHARS, ViewerPlace, WatchChat,
};
pub use chat_desktop::{
    ASK_TIMEOUT, AskChat, ChatAskAnswer, ChatDesktopQuery, ChatQuestion, CopySessionMode,
    MAX_ASK_ANSWER_BYTES, MAX_ASKS_PER_CHAT, WORKTREE_REMOVE_TIMEOUT,
};
pub use chat_host::{
    AttachChatHost, AttachTerminal, ChatHost, ChatHostAttached, ChatHostDetachReason,
    ChatHostEndedBy, ChatHostImage, ChatHostImageAdded, ChatHostImageTarget, ChatHostQuery,
    ChatHostRecovery, ChatHostReplay, ChatHostRole, ChatHostRoleState, ChatHostRoleStatus,
    ChatHostSlot, ChatHostState, ChatHostTarget, ChatRecord, ChatRecoveryCause, ChatRecoveryState,
    MAX_CHAT_HOST_IMAGE_BYTES, MAX_CHAT_HOST_IMAGES, MAX_CHAT_HOSTS, MAX_CHAT_IMAGE_BYTES,
    MAX_CHAT_IMAGES_BYTES, MAX_CHAT_RECORD_BYTES, MAX_CHAT_RECORD_DEPTH, NewChatHost,
    PutChatHostImage, UpdateChatHost,
};
pub use chat_tasks::{ChatRunningTasks, RUNNING_TASKS_EVERY, RunningTasksQuery};
pub use claude_choices::{CLAUDE_EFFORTS, CLAUDE_MODELS, is_claude_effort, is_claude_model};
pub use claude_launch::{ClaudeExtensionStatus, ClaudeLaunchOption, ClaudeLaunchVariable};
pub use components::{
    ComponentId, ComponentInfo, ComponentState, ComponentTarget, InstallComponent,
};
pub use conversation_index::{
    ArrangeProjects, ConversationIndex, ConversationIndexChanged, ConversationIndexSource,
    ConversationStart, IndexedConversation, IndexedProject, LinkConversation,
    MAX_ARRANGED_PROJECTS, MAX_INDEXED_CONVERSATIONS, MAX_PROJECT_PATH,
};
pub use conversations::{
    ConversationDeleted, ConversationLabel, ConversationLabels, ConversationOrigin,
    ConversationOriginsQuery, ConversationSyncProblem, ConversationSyncState,
    ConversationSyncStatus, ConversationTarget, DeleteConversation, MAX_CONVERSATION_TITLE,
    MAX_ORIGIN_QUERY, OpenConversation, PinConversation, RenameConversation,
};
pub use delivery::{DeliveryState, DeliveryUpdate};
pub use desktop_app::{DesktopAppOpened, DesktopInstallProgress, OpenDesktopApp};
pub use disk::{AccountDiskUsage, DiskUsage};
pub use doctor::{Check, CheckId, CheckOutcome, CheckStatus};
pub use error::{ApiError, ErrorCode};
pub use event::{Event, Notice, NoticeCode, Progress, Removed, SessionClosed, StatusChanged};
pub use feedback::{
    AddFeedbackImage, ClaudeFeedback, ClaudeFeedbackImage, ClaudeFeedbackSummary,
    ClaudeFeedbackTarget, FeedbackDraft, FeedbackImage, FeedbackImageTarget, FeedbackItem,
    FeedbackItemKind, FeedbackKind, FeedbackLimits, FeedbackPhase, FeedbackProgress,
    FeedbackReceipt, FeedbackTarget, MAX_FEEDBACK_DESCRIPTION, MAX_FEEDBACK_SUMMARY,
    MAX_FEEDBACK_TITLE, PrepareFeedback, SubmitFeedback,
};
pub use frame::{Frame, FrameCodec, FrameError, MAX_FRAME_LEN};
pub use guard::{GuardItem, GuardItemKind, GuardItemState, GuardTarget};
pub use handshake::{
    ClientHello, ClientKind, HANDSHAKE_TIMEOUT, Hello, Mismatch, PROTOCOL_VERSION, ServerHello,
    Welcome,
};
pub use instructions::{ClaudeInstructions, SetClaudeInstructions};
pub use login::{LoginFinished, LoginOutcome, LoginRequest, LoginTarget};
pub use mcp::{
    HostCheckProblem, HostControlStatus, McpRoute, McpServer, McpServerTarget, McpServers,
    McpSource, McpTransport, McpVmScope, NewMcpServer, NewMcpTransport, SetMcpEnabled,
};
pub use message::{Request, Response, ResponseBody, ServerMessage};
pub use params::{
    AddFolder, CheckFolder, ClaudeVersionChange, CredentialsChange, DeleteInstance, FolderTarget,
    InstancePatch, InstanceTarget, NewInstance, NewProxy, PreferencesPatch, ProxyLocationChange,
    ProxyPatch, ProxyTarget, ResourcesPatch, SetFolderAccess, ShutdownParams, StartInstance,
    StopAll, StopInstance, SubscribeParams, TaskLimitChange, TerminalPatch, UpdateInstance,
    UpdateProxy,
};
pub use params::{RESET_CONFIRMATION, ResetParams, SetFolderReadOnly};
pub use port_forward::{
    NewPortForward, PortForward, PortForwardState, PortForwardTarget, PortInterface,
    UpdatePortForward,
};
pub use proxy::{
    DraftProxy, ProxyCheck, ProxyHealth, ProxyHealthChanged, ProxyLink, ProxyLinkPreview,
    ProxyLocation,
};
pub use remote::{
    AnswerPairing, MAX_PAIRED_PHONES, MAX_PHONE_APP_VERSION_BYTES, MAX_PHONE_NAME_BYTES,
    MAX_PHONE_NOTICES, MAX_REMOTE_ACTIVITY, PAIRING_OFFER_LIFETIME, PAIRING_REQUEST_TIMEOUT,
    PRESENCE_TIMEOUT, PairedPhone, PairedPhoneRemoved, PairingQr, PairingQrText, PairingView,
    PhoneName, PhoneNotice, PhoneNoticeKind, PhoneNoticeTarget, PhonePlatform, RemoteAction,
    RemoteActivity, RemoteActivityQuery, RemoteLink, RemoteLinkReason, RemoteLinkState,
    RemoteOutcome, RemoteStatus, RemovePairedPhone, SetRemoteEnabled, UpdatePairedPhone,
};
pub use share_page::{
    SetSharePageEnabled, SetSharePageExpiry, SharePage, SharePageStatus, SharePageTarget,
    SharePageUsage, SharePages,
};
pub use shortcuts::{
    CommandStatus, InstallShortcuts, LinkState, Resolution, ShellProblem, ShortcutStatus,
};
pub use ssh_access::{ConnectSsh, SshAccess, SshAccessState, SshAccessTest, SshConnected};
pub use ssh_server::{
    DraftSshServer, ImportSshHost, ImportSshServers, InstallSshKey, MAX_SSH_IMPORT, MAX_SSH_NOTE,
    NewSshServer, OpenSshTerminal, SetSshServerAccess, SshAuth, SshAuthInput, SshConfigHost,
    SshConfigKeyState, SshForward, SshForwardTarget, SshHostKey, SshHostKeyStatus, SshImportResult,
    SshKeyInfo, SshKeyOrigin, SshPresentedHostKey, SshRoute, SshSecret, SshServer,
    SshServerActivity, SshServerTarget, SshTerminalOpened, SshTestResult, TestSshServer,
    UpdateSshServer,
};
pub use status::SetupProgress;
pub use status::{
    BootPhase, ClaudeCodeStatus, InstanceState, InstanceStatus, MailboxRenewal,
    ReceiverPluginState, ReceiverPluginStatus, SessionInfo, SessionKind, SetupState, SetupStep,
};
pub use stream::{
    AttachParams, Attached, ExitStatus, MAX_ARGS, MAX_ARGS_BYTES, MAX_PASTE_IMAGE_BYTES,
    MAX_PASTE_IMAGE_DIMENSION, MAX_PASTE_IMAGE_PIXELS, MAX_TAIL_LINES, Program, Signal,
    StreamCommand, StreamEvent, TailLogs, Tailing, TerminalEnv, TtyRequest, TtySize,
};
pub use team::{
    AgentCli, AgentModel, AgentOptions, AgentOptionsQuery, CleanTeamJob, DeleteTeamJobs,
    DetectedHostAgent, HostAgent, HostAgentKind, HostAgentTarget, MAX_DELETED_JOBS, NewHostAgent,
    ReplyToTeamJob, SetTeam, TeamChangedFile, TeamDeleteReason, TeamDeleteRefusal, TeamDeleted,
    TeamJob, TeamJobReport, TeamJobState, TeamJobTarget, TeamNoteKind, TeamSettings, TeamWorkLoss,
    TeamWorktreeQueue, TeamWorktreeWait, UpdateHostAgent,
};
pub use team_checks::{
    DEFAULT_CHECK_ROUNDS, DEFAULT_CHECK_TIMEOUT_MINUTES, DEFAULT_DIGEST_MINUTES,
    DEFAULT_DIGEST_TASKS, MAX_CHECK_COMMAND_BYTES, MAX_CHECK_OUTPUT_BYTES, MAX_CHECK_ROUNDS,
    MAX_CHECK_TIMEOUT_MINUTES, MAX_DIGEST_MINUTES, MAX_DIGEST_TASKS, SetTeamProject,
    SetTeamReviewPolicy, SetTeamRisk, TeamCheck, TeamCheckAction, TeamCheckOutcome, TeamProject,
    TeamProjectsQuery, TeamReviewPolicy, TeamRisk,
};
pub use team_live::{
    AddTeamImage, MAX_STEER_IMAGE_BYTES, MAX_STEER_IMAGES, MAX_TRANSCRIPT_PAGE, SteerTeamJob,
    TeamDeliveryState, TeamImage, TeamImageAdded, TeamInput, TeamJobEvent, TeamJobEvents,
    TeamJobItem, TeamOutputStream, TeamSpeaker, TeamSteerWhen, TeamSteered, TeamTodo,
    TeamTodoStatus, TeamTranscript, TeamTranscriptQuery,
};
pub use team_notify::{
    AdoptTeamJob, MAX_CONVERSATION_ID, MAX_TEAM_NOTIFICATION_CHARS, MAX_TEAM_NOTIFICATIONS,
    TeamNotification, TeamNotificationKind, TeamNotified, TeamTaskTools, TeamTaskToolsOpened,
};
pub use team_orders::{
    AcceptTeamTask, CreateTeamTasks, EndTeamRest, MAX_CRITERIA_BYTES, MAX_DEPENDENCIES,
    MAX_NEW_TASKS, MAX_REVIEW_BYTES, MAX_WATCHED_CONVERSATIONS, MoveTeamTask, ReassignTeamTask,
    SendBackTeamTask, SetTeamFactory, TeamAcceptance, TeamAcceptanceReason, TeamAcceptanceState,
    TeamAttempt, TeamAttemptCause, TeamCancelled, TeamCreated, TeamEligibility, TeamHistoryEntry,
    TeamJobHistory, TeamNewTask, TeamPriority, TeamReassigned, TeamRestReason, TeamRetry,
    TeamReview, TeamTokens, TeamVerdict, TeamWaitReason, TeamWaiting, TeamWatching, TeamWorker,
    TeamWorkerKind, TeamWorkerRest, UpdateTeamTask,
};
pub use team_questions::{
    AnswerTeamQuestion, MAX_ANSWER_BYTES, MAX_EVIDENCE_BYTES, MAX_OPTION_CHARS, MAX_QUESTION_BYTES,
    MAX_QUESTION_OPTIONS, MIN_QUESTION_OPTIONS, TeamAnswer, TeamQuestion, TeamQuestionKind,
    TeamQuestionTo,
};
pub use team_quota::{
    NEARLY_FULL_FIVE_HOUR_PERCENT, NEARLY_FULL_WEEKLY_PERCENT, TeamAccountQuota, TeamHandoverCause,
    TeamQuotaReading, TeamQuotaState, TeamQuotaWindow,
};
pub use teams::{
    DEFAULT_FAILURES_BEFORE_SWITCH, DeleteTeam, LEAD_ROLE, MAX_FAILURES_BEFORE_SWITCH,
    MAX_MEMBER_CONCURRENCY, MAX_ROLE_DUTY_BYTES, MAX_ROLE_MEMBERS, MAX_ROLE_MONOGRAM_CHARS,
    MAX_ROLE_NAME_CHARS, MAX_TEAM_FOLDERS, MAX_TEAM_MEMORY_BYTES, MAX_TEAM_NAME_CHARS,
    MAX_TEAM_ROLES, MAX_TEAMS, MoveTeamRole, NewTeam, NewTeamRole, SetTeamMembers, SetTeamMemory,
    SetTeamRoleImage, Team, TeamColor, TeamMember, TeamMemberName, TeamMemberRef,
    TeamMemberSetting, TeamMemory, TeamMemoryAuthor, TeamRole, TeamRoleAvatar, TeamRoleIcon,
    TeamRoleImage, TeamRolePreset, TeamRoleRules, TeamRoleTarget, TeamRules, TeamTarget,
    UpdateTeam, UpdateTeamRole, is_goal_id, is_role_id, is_team_id,
};
pub use teams_checks::{
    DEFAULT_CHECK_ID, MAX_CHECK_NAME_CHARS, MAX_PROJECT_CHECKS, SetTeamsProject,
    SetTeamsReviewPolicy, TeamCheckDef, TeamCheckWhen, TeamsProject, TeamsReviewPolicy,
    is_check_id,
};
pub use teams_dispatch::{
    CostPreference, CostTier, CrossReview, DEFAULT_LEAD_SELF_MINUTES, MAX_CHECK_ID_CHARS,
    MAX_DAILY_RUN_HOURS, MAX_ESTIMATE_MINUTES, MAX_GOAL_TASKS, MAX_LEAD_SELF_MINUTES,
    MAX_MILESTONE_CHARS, MAX_NO_CONFLICT, MAX_PLACEMENT_FACTORS, MAX_TASK_CHECKS, MAX_TEAM_RUNNING,
    MAX_WORK_AREA_BYTES, MAX_WORK_AREAS, PlaceTeamTask, REROUTE_AFTER_MINUTES,
    SetTeamDispatchPolicy, SetTeamRoleKinds, TaskPlatform, TaskSize, TeamDispatchPolicy,
    TeamFallbackStep, TeamPlacement, TeamPlacementFactor, TeamWork, WorkKind, WorkPlatform,
    WorkerEngine,
};
pub use teams_goals::{
    MAX_ACTIVITY_PAGE, MAX_ACTIVITY_TEXT_CHARS, MAX_GOAL_TEXT_BYTES, MAX_GOAL_TITLE_CHARS,
    MAX_LEAD_CHANGES, StartTeamGoal, TeamActivity, TeamActivityBatch, TeamActivityPage,
    TeamActivityQuery, TeamActivityWhat, TeamGoal, TeamGoalState, TeamGoalTarget,
    TeamGoalWaitCause, TeamGoalWaiting, TeamLeadChange, UpdateTeamGoal,
};
pub use teams_integration::{
    INTEGRATION_BRANCH_PREFIX, LandTeamGoal, MAX_CHECK_RESULT_OUTPUT_BYTES,
    MAX_CONFLICT_FILE_CHARS, MAX_CONFLICT_FILES, MAX_FINAL_ROUNDS, MAX_INTEGRATION_ROUNDS,
    MAX_MERGE_NOTE_CHARS, TeamCheckResult, TeamIntegrateCause, TeamIntegrates, TeamIntegration,
    TeamIntegrationCheck, TeamIntegrationProblem, TeamIntegrationState, TeamLanding, TeamMergeItem,
    TeamMergeRecord, TeamMergeState, integration_branch,
};
pub use teams_matrix::{
    MAX_MATRIX_CELLS, SetTeamGoalMatrix, TeamGoalMatrix, TeamMatrixCell, TeamMatrixResult,
};
pub use teams_outcomes::{
    CAPABLE_BY_RECORD, MIN_OUTCOME_SAMPLE, OUTCOME_HALF_LIFE_DAYS, OUTCOME_PRIOR_WEIGHT,
    OUTCOMES_KEPT_DAYS, TeamOutcomeStat, TeamOutcomesQuery,
};
pub use teams_profiles::{
    ClassDefaults, DispatchDefaults, PresetKinds, ProfileClass, RelatedKinds, SetTeamWorkerProfile,
    TeamProfileCustom, TeamQuotaBasis, TeamQuotaEstimate, TeamWorkerProfile, dispatch_defaults,
};
pub use teams_review::{
    ESCALATE_AFTER_REJECTIONS, MAX_ESCALATION_LEVEL, MAX_FINDING_CHARS, MAX_REVIEW_FINDINGS,
    MAX_REVIEW_ROUNDS, MAX_REVIEW_SUMMARY_CHARS, REVIEW_SMALL_LINES, TeamCrossReview,
    TeamCrossReviewOutcome, TeamEscalated, TeamEscalation, TeamJobFlow, TeamReviewFinding,
    TeamReviewLink, TeamReviewTarget, TeamReviewVerdict, TeamReviewVerdictInput, VERDICT_PREFIX,
    written_verdict,
};
pub use teams_suggestions::{
    ActOnTeamSuggestion, MAX_SUGGESTION_JOBS, MAX_TEAM_SUGGESTIONS, TeamSuggestion,
    TeamSuggestionAction, TeamSuggestionState, is_suggestion_id,
};
pub use teams_work::{
    CreateTeamRoleTasks, HoldTeamWorker, MAX_DECISIONS, MAX_HANDOFF_ITEM_CHARS, MAX_OPEN_QUESTIONS,
    MAX_PACK_REPORT_BYTES, MAX_PROGRESS_ITEMS, MAX_RELATED_TASKS, TeamAssignment, TeamDecision,
    TeamExecutor, TeamGoalRef, TeamHandoff, TeamHandoffSource, TeamHandoffView, TeamJobPlace,
    TeamProgressCount, TeamProgressItem, TeamProgressState, TeamRelated, TeamRelatedTask,
    TeamWorkerState, TeamWorkerView,
};
pub use traffic::TrafficSample;
pub use update::{UpdateFile, UpdateRelease, UpdateState, UpdateStatus};
pub use usage::{InstanceUsage, LINUX_USAGE_PERIOD_SECS, LinuxUsage, UsageQuery};
pub use view::{
    FolderCause, FolderCheck, FolderIssue, FolderState, FolderTaskChange, FolderTaskShare,
    FolderView, InstanceView, OsError, RuntimeKind, Snapshot, SystemStatus,
};
pub use wallpaper::{
    BeginWallpaperUpload, MAX_WALLPAPER_INPUT_BYTES, SetWallpaper, WALLPAPER_CHUNK_BYTES,
    WALLPAPER_MAX_EDGE, Wallpaper, WallpaperChunk, WallpaperPatch, WallpaperQuery, WallpaperUpload,
};
pub use web_sign_in::{
    BrowserLink, IdentityProvider, LinkedIdentity, Passkey, PasskeyTarget, SignInMethods,
    StartWebSignIn, WebSignIn, WebSignInMethod, WebSignInProblem, WebSignInState,
};

/// Version of this crate, reported in handshakes.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
