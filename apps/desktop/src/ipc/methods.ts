import type {
  AcceptTeamTask,
  AccountArchiveCreated,
  AccountArchiveImported,
  AccountArchiveSummary,
  ActOnTeamSuggestion,
  AddChatImage,
  AddFeedbackImage,
  AddFolder,
  AddTeamImage,
  AdoptTeamJob,
  AgentCli,
  AgentOptions,
  AgentOptionsQuery,
  AnswerPairing,
  AnswerTeamQuestion,
  ArchiveOperationTarget,
  ArrangeProjects,
  AskChat,
  AuthStatus,
  BackupCreated,
  BackupSummary,
  BeginWallpaperUpload,
  BrowserLink,
  BrowserLocalService,
  BrowserLocalServicesQuery,
  BrowserStatus,
  ChatAskAnswer,
  ChatCommand,
  ChatCommandResult,
  ChatDesktop,
  ChatDesktopCommand,
  ChatDesktopQuery,
  ChatHello,
  ChatHelloAnswer,
  ChatHost,
  ChatHostImage,
  ChatHostImageAdded,
  ChatHostImageTarget,
  ChatHostQuery,
  ChatHostTarget,
  ChatImageAdded,
  ChatImageChunk,
  ChatImageQuery,
  ChatItemsPage,
  ChatItemsQuery,
  ChatListPage,
  ChatListQuery,
  ChatRunningTasks,
  ChatStarted,
  Check,
  CheckFolder,
  ClaudeExtensionStatus,
  ClaudeFeedback,
  ClaudeFeedbackSummary,
  ClaudeFeedbackTarget,
  ClaudeInstructions,
  ClaudeLaunchOption,
  CleanTeamJob,
  ComponentInfo,
  ComponentTarget,
  ConversationDeleted,
  ConversationIndex,
  ConversationLabels,
  ConversationOrigin,
  ConversationOriginsQuery,
  ConversationSyncStatus,
  ConversationTarget,
  CreateAccountArchive,
  CreateBackup,
  CreateTeamRoleTasks,
  CreateTeamTasks,
  DeleteConversation,
  DeleteInstance,
  DeleteTeam,
  DeleteTeamJobs,
  DetectedHostAgent,
  DiskUsage,
  DraftProxy,
  EndTeamRest,
  FeedbackDraft,
  FeedbackImage,
  FeedbackImageTarget,
  FeedbackReceipt,
  FeedbackTarget,
  FolderCheck,
  FolderTarget,
  FolderView,
  GuardItem,
  GuardTarget,
  HoldTeamWorker,
  HostAgent,
  HostAgentTarget,
  HostControlStatus,
  ImportSshServers,
  InstallComponent,
  InstallShortcuts,
  InstallSshKey,
  InstanceAvatar,
  InstanceStatus,
  InstanceTarget,
  InstanceUsage,
  InstanceView,
  ItemTextPage,
  ItemTextQuery,
  LandTeamGoal,
  LinkConversation,
  LinkedIdentity,
  LoginTarget,
  MarkChatSeen,
  McpServer,
  McpServers,
  McpServerTarget,
  MoveTeamRole,
  MoveTeamTask,
  NewChatHost,
  NewHostAgent,
  NewInstance,
  NewMcpServer,
  NewPortForward,
  NewProxy,
  NewSshServer,
  NewTeam,
  NewTeamRole,
  OpenAccountArchive,
  OpenBackup,
  OpenBrowser,
  OpenConversation,
  PairedPhone,
  PairedPhoneRemoved,
  PairingQr,
  PairingView,
  Passkey,
  PasskeyTarget,
  PhoneNoticeTarget,
  PinConversation,
  PlaceTeamTask,
  PortForward,
  PortForwardTarget,
  PortInterface,
  Preferences,
  PreferencesPatch,
  PrepareFeedback,
  PresetSummary,
  ProxyCheck,
  ProxyLink,
  ProxyLinkPreview,
  ProxyServer,
  ProxyTarget,
  PutChatHostImage,
  ReassignTeamTask,
  RegisterAccount,
  RemoteActivity,
  RemoteActivityQuery,
  RemoteStatus,
  RemoveBrowserLocalService,
  RemovePairedPhone,
  RenameConversation,
  ReplyToTeamJob,
  ResetParams,
  RestoreReport,
  RunningTasksQuery,
  SendAuthCode,
  SendBackTeamTask,
  SessionInfo,
  SetAvatar,
  SetBrowserLocalService,
  SetClaudeInstructions,
  SetFolderAccess,
  SetFolderReadOnly,
  SetInstanceAvatar,
  SetMcpEnabled,
  SetRemoteEnabled,
  SetSharePageEnabled,
  SetSharePageExpiry,
  SetSshServerAccess,
  SetTeam,
  SetTeamDispatchPolicy,
  SetTeamFactory,
  SetTeamGoalMatrix,
  SetTeamMembers,
  SetTeamMemory,
  SetTeamProject,
  SetTeamReviewPolicy,
  SetTeamRisk,
  SetTeamRoleImage,
  SetTeamRoleKinds,
  SetTeamsProject,
  SetTeamsReviewPolicy,
  SetTeamWorkerProfile,
  SetWallpaper,
  SharePage,
  SharePages,
  SharePageTarget,
  ShortcutStatus,
  ShutdownParams,
  SignIn,
  SignInOptions,
  Snapshot,
  SshAccess,
  SshAccessTest,
  SshConfigHost,
  SshForwardTarget,
  SshImportResult,
  SshServer,
  SshServerActivity,
  SshServerTarget,
  SshTestResult,
  StartChat,
  StartInstance,
  StartTeamGoal,
  StartWebSignIn,
  SteerTeamJob,
  StopAll,
  StopInstance,
  SubmitFeedback,
  SystemStatus,
  Team,
  TeamAcceptance,
  TeamAccountQuota,
  TeamActivityPage,
  TeamActivityQuery,
  TeamDeleted,
  TeamGoal,
  TeamGoalMatrix,
  TeamGoalTarget,
  TeamHandoffView,
  TeamImageAdded,
  TeamIntegration,
  TeamJob,
  TeamJobHistory,
  TeamJobReport,
  TeamJobTarget,
  TeamMemory,
  TeamNotification,
  TeamNotified,
  TeamOutcomeStat,
  TeamOutcomesQuery,
  TeamProject,
  TeamProjectsQuery,
  TeamRelated,
  TeamReviewPolicy,
  TeamRoleImage,
  TeamRoleTarget,
  TeamSettings,
  TeamSteered,
  TeamSuggestion,
  TeamsProject,
  TeamsReviewPolicy,
  TeamTarget,
  TeamTranscript,
  TeamTranscriptQuery,
  TeamWatching,
  TeamWorkerProfile,
  TeamWorkerRest,
  TeamWorkerView,
  TestSshServer,
  UpdateChatHost,
  UpdateFile,
  UpdateHostAgent,
  UpdateInstance,
  UpdatePairedPhone,
  UpdatePortForward,
  UpdateProfile,
  UpdateProxy,
  UpdateSshServer,
  UpdateStatus,
  UpdateTeam,
  UpdateTeamGoal,
  UpdateTeamRole,
  UpdateTeamTask,
  UsageQuery,
  Wallpaper,
  WallpaperChunk,
  WallpaperQuery,
  WallpaperUpload,
} from './types';

/** Unary methods, mirroring `methods!` in crates/cm-proto/src/method.rs. */
export interface Methods {
  'account.archive.create': { params: CreateAccountArchive; result: AccountArchiveCreated };
  'account.archive.inspect': { params: OpenAccountArchive; result: AccountArchiveSummary };
  'account.archive.import': { params: OpenAccountArchive; result: AccountArchiveImported };
  /** Stops the named export, inspection or import, which then fails with `cancelled`. */
  'account.archive.cancel': { params: ArchiveOperationTarget; result: null };
  'system.status': { params: null; result: SystemStatus };
  'auth.status': { params: null; result: AuthStatus };
  /** Whether sending a code needs the human check; `true` whenever the server can't say. */
  'auth.signInOptions': { params: null; result: SignInOptions };
  /** Sends an email code once the server accepted the Turnstile token. */
  'auth.sendCode': { params: SendAuthCode; result: null };
  'auth.register': { params: RegisterAccount; result: AuthStatus };
  'auth.login': { params: SignIn; result: AuthStatus };
  'auth.logout': { params: null; result: AuthStatus };
  /** Starts signing in in the system browser; `auth.changed` shows it waiting, then how it ended. */
  'auth.startWebSignIn': { params: StartWebSignIn; result: BrowserLink };
  /** Stops waiting for the browser and forgets a failed sign-in there. */
  'auth.cancelWebSignIn': { params: null; result: AuthStatus };
  /** The signed-in person's passkeys, oldest first. */
  'auth.passkeys': { params: null; result: Passkey[] };
  'auth.removePasskey': { params: PasskeyTarget; result: null };
  /** A one-time page for the system browser that adds a passkey. */
  'auth.addPasskey': { params: null; result: BrowserLink };
  /** The GitHub and Google accounts the person signed in with. */
  'auth.identities': { params: null; result: LinkedIdentity[] };
  'profile.update': { params: UpdateProfile; result: AuthStatus };
  'profile.setAvatar': { params: SetAvatar; result: AuthStatus };
  'profile.removeAvatar': { params: null; result: AuthStatus };
  /** What the background service knows about a newer version; checking is separate. */
  'update.status': { params: null; result: UpdateStatus };
  /** Asks the server now; answers once it knows. */
  'update.check': { params: null; result: UpdateStatus };
  /** Starts downloading and verifying the latest version; `update.changed` events follow. */
  'update.download': { params: null; result: UpdateStatus };
  /** The downloaded, verified update, for the app shell that installs it. */
  'update.file': { params: null; result: UpdateFile };
  'system.snapshot': { params: null; result: Snapshot };
  'system.shutdown': { params: ShutdownParams; result: null };
  'system.doctor': { params: null; result: Check[] };
  /** Bytes allocated by category and by account; `isPartial` when some are lower bounds. */
  'system.diskUsage': { params: null; result: DiskUsage };
  /** Deletes every account, proxy, folder, and preference; `confirm` is `RESET_CONFIRMATION`. */
  'system.reset': { params: ResetParams; result: null };
  /** Gathers and cleans logs for a report into a draft that stays on this computer. */
  'feedback.prepare': { params: PrepareFeedback; result: FeedbackDraft };
  /** Adds a screenshot, re-encoded as PNG without its metadata. */
  'feedback.addImage': { params: AddFeedbackImage; result: FeedbackImage };
  'feedback.removeImage': { params: FeedbackImageTarget; result: null };
  /** Sends the report; `feedback.progress` events follow. Again after a failure, it resumes. */
  'feedback.submit': { params: SubmitFeedback; result: FeedbackReceipt };
  /** Stops a sending report and forgets the draft. */
  'feedback.discard': { params: FeedbackTarget; result: null };
  /** Reports the accounts' Claude sent by itself with `cm-feedback`, newest first. */
  'feedback.claudeList': { params: null; result: ClaudeFeedbackSummary[] };
  /** Exactly what one of them sent. */
  'feedback.claudeGet': { params: ClaudeFeedbackTarget; result: ClaudeFeedback };
  /** The signed-in person's published pages, newest change first, and their allowance. */
  'sharePage.list': { params: null; result: SharePages };
  /** Turns a link off (it then says so) or on; a page staff locked can't be turned on. */
  'sharePage.setEnabled': { params: SetSharePageEnabled; result: SharePage };
  /** When the link stops working by itself; `null` for never. A past time is refused. */
  'sharePage.setExpiry': { params: SetSharePageExpiry; result: SharePage };
  /** Removes the page and its files; the link stops working at once. */
  'sharePage.delete': { params: SharePageTarget; result: null };
  'instance.list': { params: null; result: InstanceView[] };
  'instance.get': { params: InstanceTarget; result: InstanceView };
  'instance.create': { params: NewInstance; result: InstanceView };
  'instance.update': { params: UpdateInstance; result: InstanceView };
  'instance.delete': { params: DeleteInstance; result: null };
  /** Keeps a square of the picture as the account's avatar, re-encoded as a 512-pixel PNG. */
  'instance.setAvatar': { params: SetInstanceAvatar; result: InstanceView };
  /** Goes back to the account's initial on its color. */
  'instance.clearAvatar': { params: InstanceTarget; result: InstanceView };
  /** The account's picture as a PNG `data:` URL; null when it has none. */
  'instance.avatar': { params: InstanceTarget; result: InstanceAvatar | null };
  'instance.start': { params: StartInstance; result: InstanceStatus };
  'instance.stop': { params: StopInstance; result: InstanceStatus };
  'instance.restart': { params: StartInstance; result: InstanceStatus };
  'instance.stopAll': { params: StopAll; result: null };
  'instance.sessions': { params: InstanceTarget; result: SessionInfo[] };
  /** What the account's Linux costs this computer now; polled while its page is on screen. */
  'instance.usage': { params: UsageQuery; result: InstanceUsage };
  /** `~/.claude/CLAUDE.md` in the account's Linux; `instance_not_running` unless it runs. */
  'instructions.get': { params: InstanceTarget; result: ClaudeInstructions };
  /** Saves it while it still holds `revision`; `instructions_changed` otherwise. */
  'instructions.set': { params: SetClaudeInstructions; result: ClaudeInstructions };
  /** Every account, with whether this computer's `ssh` may reach its Linux. */
  'ssh.list': { params: null; result: SshAccess[] };
  /** Adds the account to the user's SSH settings; refused whole when it cannot be done. */
  'ssh.enable': { params: InstanceTarget; result: SshAccess };
  /** Takes the account out of the user's SSH settings and ends its connections. */
  'ssh.disable': { params: InstanceTarget; result: SshAccess };
  /** Signs in with this computer's `ssh`; never starts the account. */
  'ssh.test': { params: InstanceTarget; result: SshAccessTest };
  /** Every registered SSH server, by name. */
  'sshServer.list': { params: null; result: SshServer[] };
  /** Refused with `name_taken`, `invalid_host`, `ssh_key_*`; `generate` with a password signs in. */
  'sshServer.add': { params: NewSshServer; result: SshServer };
  /** Replaces everything but the accounts; connections made with the old settings close. */
  'sshServer.update': { params: UpdateSshServer; result: SshServer };
  /** Forgets the server and its secret; `ssh_server_in_use` while another jumps through it. */
  'sshServer.remove': { params: SshServerTarget; result: null };
  /** Which accounts' Claude may use the server; replaces the whole list. */
  'sshServer.setAccess': { params: SetSshServerAccess; result: SshServer };
  /** Signs in without saving; failures come back in the result, not as an error. */
  'sshServer.test': { params: TestSshServer; result: SshTestResult };
  /** Adds the server's key to its `authorized_keys`, signing in once with a password. */
  'sshServer.installKey': { params: InstallSshKey; result: SshServer };
  /** The hosts of `~/.ssh/config` that can be imported. */
  'sshServer.scanConfig': { params: null; result: SshConfigHost[] };
  /** Registers each host on its own; one failure does not stop the rest. */
  'sshServer.import': { params: ImportSshServers; result: SshImportResult[] };
  /** What each server is doing now: connections, jobs, transfers, forwarded ports. */
  'sshServer.activity': { params: null; result: SshServerActivity[] };
  /** Closes a port an account's Claude forwarded. */
  'sshServer.closeForward': { params: SshForwardTarget; result: null };
  /** The real machines an account's hardware profile can be built from, for this host. */
  /** Where a conversation is open now; places that can't answer in time are left out. */
  'conversations.inUse': { params: ConversationTarget; result: OpenConversation[] };
  /** Which account started each conversation; one this computer started is not listed. */
  'conversations.origins': { params: ConversationOriginsQuery; result: ConversationOrigin[] };
  /** Every account's conversation sync; one that can't be asked in time still has an answer. */
  'conversations.status': { params: null; result: ConversationSyncStatus[] };
  /** The titles the person gave the account's conversations and which are pinned. */
  'conversations.labels': { params: InstanceTarget; result: ConversationLabels };
  /** A title of the person's own, or none for the automatic one; Claude's files stay as they are. */
  'conversations.rename': { params: RenameConversation; result: ConversationLabels };
  /** Pins a conversation to the top of the list, after those pinned before it. */
  'conversations.pin': { params: PinConversation; result: ConversationLabels };
  /**
   * Deletes a conversation for good, with its title and pin; `conversation_in_use` while it is
   * open, unless only this account's Linux holds it and `stop` agrees to end it there.
   */
  'conversations.delete': { params: DeleteConversation; result: ConversationDeleted };
  /**
   * Every conversation of the account, grouped by project folder in the person's order, with
   * sub-session links; also while its Linux is stopped (`source` says how fresh it is).
   */
  'conversations.index': { params: InstanceTarget; result: ConversationIndex };
  /** Puts the account's project folders in the person's order; an empty list undoes it. */
  'conversations.arrangeProjects': { params: ArrangeProjects; result: null };
  /** Records which conversation a sub-session was started from, or forgets it. */
  'conversations.link': { params: LinkConversation; result: null };
  'hardware.presets': { params: null; result: PresetSummary[] };
  /** The launch options an account can turn on for its `claude` sessions; fixed per daemon. */
  'claude.launchOptions': { params: null; result: ClaudeLaunchOption[] };
  'browser.open': { params: OpenBrowser; result: BrowserStatus };
  'browser.close': { params: InstanceTarget; result: BrowserStatus };
  'browser.status': { params: InstanceTarget; result: BrowserStatus };
  /** Reads the account browser's profile on disk; never opens the browser. */
  'browser.claudeExtension': { params: InstanceTarget; result: ClaudeExtensionStatus };
  'browser.localServices.list': {
    params: BrowserLocalServicesQuery;
    result: BrowserLocalService[];
  };
  'browser.localServices.set': { params: SetBrowserLocalService; result: BrowserLocalService };
  'browser.localServices.remove': { params: RemoveBrowserLocalService; result: null };
  'proxy.list': { params: null; result: ProxyServer[] };
  'proxy.create': { params: NewProxy; result: ProxyServer };
  'proxy.update': { params: UpdateProxy; result: ProxyServer };
  'proxy.delete': { params: ProxyTarget; result: null };
  /** Asks for the exit address through a saved proxy. */
  'proxy.test': { params: ProxyTarget; result: ProxyCheck };
  /** Asks for the exit address through proxy settings that are not saved yet. */
  'proxy.testDraft': { params: DraftProxy; result: ProxyCheck };
  /** Reads a share link or Xray outbound JSON without saving it. */
  'proxy.parseLink': { params: ProxyLink; result: ProxyLinkPreview };
  'folder.list': { params: null; result: FolderView[] };
  /** Accounts that gain access may change the folder; the others keep what they had. */
  'folder.add': { params: AddFolder; result: FolderView };
  /** Accounts kept keep their mode; accounts added may change the folder. */
  'folder.setAccess': { params: SetFolderAccess; result: FolderView };
  /** Fails with `folder_not_shared` unless the account sees the folder. */
  'folder.setReadOnly': { params: SetFolderReadOnly; result: FolderView };
  'folder.remove': { params: FolderTarget; result: null };
  'folder.refresh': { params: FolderTarget; result: FolderView };
  'folder.check': { params: CheckFolder; result: FolderCheck };
  /**
   * The account's own folder on this computer ("This computer"): made under the home folder
   * and shared with that account alone the first time, the same folder every time after.
   * Refused with `workspace_overlaps_shared` when it would lie inside or around shared folders.
   */
  'folder.workspace': { params: InstanceTarget; result: FolderView };
  'prefs.get': { params: null; result: Preferences };
  'prefs.update': { params: PreferencesPatch; result: Preferences };
  /** Starts sending a picture for the wallpaper; `avatar_invalid` when over 50 MiB. */
  'wallpaper.beginUpload': { params: BeginWallpaperUpload; result: WallpaperUpload };
  /** The next at most 4 MiB of an upload, in order. */
  'wallpaper.uploadChunk': { params: WallpaperChunk; result: null };
  /**
   * Keeps a whole upload as the app's wallpaper, re-encoded as a JPEG without metadata; the new
   * preferences carry its version. `avatar_invalid` for what it can't read, changing nothing.
   */
  'wallpaper.set': { params: SetWallpaper; result: Preferences };
  'wallpaper.clear': { params: null; result: Preferences };
  /** The wallpaper as a JPEG `data:` URL, scaled down to `maxEdge`; null when there is none. */
  'wallpaper.get': { params: WallpaperQuery; result: Wallpaper | null };
  'shortcuts.status': { params: null; result: ShortcutStatus };
  'shortcuts.install': { params: InstallShortcuts; result: ShortcutStatus };
  'shortcuts.uninstall': { params: null; result: ShortcutStatus };
  /** Fails with `backup_file_exists` unless `overwrite` is set. */
  'backup.create': { params: CreateBackup; result: BackupCreated };
  'backup.inspect': { params: OpenBackup; result: BackupSummary };
  /** Refused with `busy` while any account is up, starting, deleting, or has sessions. */
  'backup.restore': { params: OpenBackup; result: RestoreReport };
  'components.list': { params: null; result: ComponentInfo[] };
  /** Starts installing and answers at once; `component.changed` events follow. */
  'components.install': { params: InstallComponent; result: ComponentInfo };
  'components.cancel': { params: ComponentTarget; result: ComponentInfo };
  'components.remove': { params: ComponentTarget; result: ComponentInfo };
  'login.dismiss': { params: LoginTarget; result: null };
  /** What the git guard took out of shared repositories, newest first. */
  'guard.list': { params: null; result: GuardItem[] };
  /** Puts a reverted change back; `guard_file_changed` when the file changed since. */
  'guard.restore': { params: GuardTarget; result: GuardItem };
  /** This computer's MCP servers offered to the accounts' Claude Code, read afresh. */
  'port.list': { params: null; result: PortForward[] };
  'port.interfaces': { params: null; result: PortInterface[] };
  'port.add': { params: NewPortForward; result: PortForward };
  'port.update': { params: UpdatePortForward; result: PortForward };
  'port.remove': { params: PortForwardTarget; result: null };
  'mcp.list': { params: null; result: McpServers };
  /** Turns a server on or off for one account; sessions started afterwards follow. */
  'mcp.setEnabled': { params: SetMcpEnabled; result: McpServer };
  /** Refused with `invalid_request` for a name in use. */
  'mcp.add': { params: NewMcpServer; result: McpServer };
  /** Only servers added in Claude Manager; the ones from Claude Code can only be turned off. */
  'mcp.remove': { params: McpServerTarget; result: null };
  /** Permissions the built-in `host` server needs here, and the accounts using it now. */
  'host.status': { params: null; result: HostControlStatus };
  /** Ends every account's control of this computer at once. */
  'host.stop': { params: null; result: null };
  /** Whether an account may hand tasks to other accounts, and to which. */
  'team.get': { params: InstanceTarget; result: TeamSettings };
  /** Replaces the whole setting; `invalid_request` for itself or an unknown account. */
  'team.set': { params: SetTeam; result: TeamSettings };
  /** Every task on this computer not cleared yet, newest first. */
  'team.jobs': { params: null; result: TeamJob[] };
  /** Pauses when the current step ends; `team.job` events follow. */
  'team.pause': { params: TeamJobTarget; result: TeamJob };
  'team.resume': { params: TeamJobTarget; result: TeamJob };
  /** Runs a failed or paused task again with the same worker; no review round is used. */
  'team.retry': { params: TeamJobTarget; result: TeamJob };
  /** Ends a task for good; its branch and conversation stay. */
  'team.cancel': { params: TeamJobTarget; result: TeamJob };
  /** A follow-up from the app; the helper continues the same conversation and branch. */
  'team.reply': { params: ReplyToTeamJob; result: TeamJob };
  /** The helper's full report with the branch's changes. */
  'team.report': { params: TeamJobTarget; result: TeamJobReport };
  /** Removes the worktree, and the branch when asked; refused while the task runs. */
  'team.clean': { params: CleanTeamJob; result: TeamJob };
  /** What the helper did and said so far, a page at a time; `team.jobEvents` carries the rest. */
  'team.transcript': { params: TeamTranscriptQuery; result: TeamTranscript };
  /** Holds an image for the task's next `team.steer`. */
  'team.addImage': { params: AddTeamImage; result: TeamImageAdded };
  /** A message from the user to the helper, while it works or as its next run. */
  'team.steer': { params: SteerTeamJob; result: TeamSteered };
  /** Deletes tasks; `team.jobRemoved` follows for each one deleted. */
  'team.delete': { params: DeleteTeamJobs; result: TeamDeleted };
  /** Names the conversation a task was handed out in: its parent, where notifications go. */
  'team.adopt': { params: AdoptTeamJob; result: TeamJob };
  /** Every notification waiting for its conversation, oldest first. */
  'team.notifications': { params: null; result: TeamNotification[] };
  /** Notifications delivered or dismissed; `team.notifications` follows. */
  'team.notified': { params: TeamNotified; result: null };
  /** Adds tasks to a main account's queue; the scheduler starts them when someone has room. */
  'team.create': { params: CreateTeamTasks; result: TeamJob[] };
  /** Changes a task's title, text, criteria, priority, eligibility or dependencies. */
  'team.update': { params: UpdateTeamTask; result: TeamJob };
  /** Moves a waiting task in its main account's queue. */
  'team.move': { params: MoveTeamTask; result: TeamJob };
  /** Accepts a reviewed task (已完成). */
  'team.accept': { params: AcceptTeamTask; result: TeamJob };
  /** Sends a task back to the same worker and conversation with feedback (需修改). */
  'team.sendBack': { params: SendBackTeamTask; result: TeamJob };
  /** Frees a waiting task from a worker it cannot go on with; the conversation stays behind. */
  'team.reassign': { params: ReassignTeamTask; result: TeamJob };
  /** Answers a task's open question; the worker goes on in the same conversation. */
  'team.answer': { params: AnswerTeamQuestion; result: TeamJob };
  /** The main account's projects with settings (their check commands, 驗收指令). */
  'team.projects': { params: TeamProjectsQuery; result: TeamProject[] };
  /** Sets a project's check command or its time limit; only the person may. */
  'team.setProject': { params: SetTeamProject; result: TeamProject };
  /** How often the main account's conversations are woken for review. */
  'team.reviewPolicy': { params: InstanceTarget; result: TeamReviewPolicy };
  'team.setReviewPolicy': { params: SetTeamReviewPolicy; result: TeamReviewPolicy };
  /** Marks a task high-risk (its review wakes the main account at once) or not. */
  'team.setRisk': { params: SetTeamRisk; result: TeamJob };
  /** Every round of a task, oldest first. */
  'team.history': { params: TeamJobTarget; result: TeamJobHistory };
  /** Turns a main account's factory on (開工) or off (暫停); `team.changed` follows. */
  'team.setFactory': { params: SetTeamFactory; result: TeamSettings };
  /** The conversations this window shows; say it again every minute. */
  'team.watching': { params: TeamWatching; result: null };
  /** Background acceptance runs, one per conversation. */
  'team.acceptances': { params: null; result: TeamAcceptance[] };
  /** Workers that take no new tasks for now, and until when; `team.rests` keeps it current. */
  'team.rests': { params: null; result: TeamWorkerRest[] };
  /** Ends a usage-limit or failed-start rest now; answers with who rests now. */
  'team.endRest': { params: EndTeamRest; result: TeamWorkerRest[] };
  /** Each helper account's Claude usage, as its Claude Code last said; `team.quota` follows. */
  'team.quota': { params: null; result: TeamAccountQuota[] };
  /** Agents on this computer that main accounts may hand tasks to. */
  'team.agents': { params: null; result: HostAgent[] };
  /** Agent programs found on the login shell's PATH, with their versions. */
  'team.detectAgents': { params: null; result: DetectedHostAgent[] };
  /** The agent CLIs the daemon knows how to run unattended (kind `cli`). */
  'team.agentCatalog': { params: null; result: AgentCli[] };
  'team.addAgent': { params: NewHostAgent; result: HostAgent };
  'team.updateAgent': { params: UpdateHostAgent; result: HostAgent };
  /** Refused while one of its tasks runs. */
  'team.removeAgent': { params: HostAgentTarget; result: null };
  /** Runs the program's `--version` and says whether it can run now. */
  'team.checkAgent': { params: HostAgentTarget; result: HostAgent };
  /** The models and efforts the agent program itself offers; cached a few minutes. */
  'team.agentOptions': { params: AgentOptionsQuery; result: AgentOptions };
  // Role-based teams (docs/role-teams.md).
  /** A task's handoff pack (交接包), who worked on it and who would take it next. */
  'team.handoff': { params: TeamJobTarget; result: TeamHandoffView };
  /** What touches a task, read-only (其他角色現在). */
  'team.related': { params: TeamJobTarget; result: TeamRelated };
  /** Every team, in the order they were made; `teams.changed` and `teams.removed` follow. */
  'teams.list': { params: null; result: Team[] };
  'teams.create': { params: NewTeam; result: Team };
  /** What is given replaces what the team had. */
  'teams.update': { params: UpdateTeam; result: Team };
  /** `busy` while something of it runs, unless `cancel`. */
  'teams.delete': { params: DeleteTeam; result: null };
  'teams.addRole': { params: NewTeamRole; result: Team };
  /** Replaces every field but the id, the preset and the members. */
  'teams.updateRole': { params: UpdateTeamRole; result: Team };
  /** Refused for 監工 and while the role has unfinished tasks. */
  'teams.removeRole': { params: TeamRoleTarget; result: Team };
  'teams.moveRole': { params: MoveTeamRole; result: Team };
  'teams.setRoleImage': { params: SetTeamRoleImage; result: Team };
  'teams.roleImage': { params: TeamRoleTarget; result: TeamRoleImage | null };
  /** A role's whole member list, in switching order, each with its own concurrency. */
  'teams.setMembers': { params: SetTeamMembers; result: Team };
  'teams.memory': { params: TeamTarget; result: TeamMemory };
  /** `conflict` when no longer at `revision`; `invalid_request` (`reason: secret`) for secrets. */
  'teams.setMemory': { params: SetTeamMemory; result: TeamMemory };
  /** The team's projects with a check command or time limit (owner's decision 4). */
  'teams.projects': { params: TeamTarget; result: TeamsProject[] };
  'teams.setProject': { params: SetTeamsProject; result: TeamsProject };
  'teams.reviewPolicy': { params: TeamTarget; result: TeamsReviewPolicy };
  'teams.setReviewPolicy': { params: SetTeamsReviewPolicy; result: TeamsReviewPolicy };
  'teams.createTasks': { params: CreateTeamRoleTasks; result: TeamJob[] };
  /** Every member as the scheduler sees it; `teams.workers` follows. */
  'teams.workers': { params: null; result: TeamWorkerView[] };
  'teams.holdWorker': { params: HoldTeamWorker; result: TeamWorkerView };
  /** A page of the activity feed, oldest first; `teams.activity` brings new lines. */
  'teams.activity': { params: TeamActivityQuery; result: TeamActivityPage };
  /** The team's goals (main conversations), newest first; `teams.goal` follows. */
  'teams.goals': { params: TeamTarget; result: TeamGoal[] };
  'teams.startGoal': { params: StartTeamGoal; result: TeamGoal };
  /** Makes sure a lead runs the goal and answers where to watch it (`chat`). */
  'teams.openGoal': { params: TeamGoalTarget; result: TeamGoal };
  'teams.updateGoal': { params: UpdateTeamGoal; result: TeamGoal };
  // Automatic dispatch (docs/team-dispatch.md).
  /** Every account and agent with its strengths, cost and platforms; `teams.profiles` follows. */
  'teams.profiles': { params: null; result: TeamWorkerProfile[] };
  /** Replaces the person's own strengths or cost for a worker; left out goes back to default. */
  'teams.setProfile': { params: SetTeamWorkerProfile; result: TeamWorkerProfile };
  /** Only the fields given change; `maxRunning: 0` removes the cap. */
  'teams.setDispatchPolicy': { params: SetTeamDispatchPolicy; result: Team };
  /** `kinds` left out returns a preset role to its preset's kinds; refused for 監工. */
  'teams.setRoleKinds': { params: SetTeamRoleKinds; result: Team };
  /** Open suggestion cards and those decided in the last 7 days; `teams.suggestion` follows. */
  'teams.suggestions': { params: TeamTarget; result: TeamSuggestion[] };
  /** `conflict` once it was decided. */
  'teams.actOnSuggestion': { params: ActOnTeamSuggestion; result: TeamSuggestion };
  /** Moves a waiting task to a role or member, pins it, or lets it be routed again. */
  'teams.placeTask': { params: PlaceTeamTask; result: TeamJob };
  // Large projects: integration branches, merge queue (docs/team-dispatch.md, phase 2).
  /** Each goal's integration branch with its merge queue; `teams.integration` keeps it current. */
  'teams.integrations': { params: TeamTarget; result: TeamIntegration[] };
  /** The person merges the integration branch into the folder's branch; never pushes. */
  'teams.landGoal': { params: LandTeamGoal; result: TeamIntegration };
  /** Puts an accepted task's merge back in its goal's queue. */
  'teams.retryMerge': { params: TeamJobTarget; result: TeamJob };
  // Platforms and learning: acceptance matrix, records (docs/team-dispatch.md, phase 3).
  /** Each goal's acceptance matrix with its latest results; `teams.goalMatrix` keeps it current. */
  'teams.goalMatrices': { params: TeamTarget; result: TeamGoalMatrix[] };
  /** The person replaces a goal's acceptance matrix (no cells removes it). */
  'teams.setGoalMatrix': { params: SetTeamGoalMatrix; result: TeamGoalMatrix };
  /** Each worker's record (成績) per model class and kind: one team's members, or everyone. */
  'teams.outcomes': { params: TeamOutcomesQuery; result: TeamOutcomeStat[] };
  /** The chat tabs whose programs the background service holds; asked first on (re)connect. */
  'chatHost.list': { params: ChatHostQuery; result: ChatHost[] };
  /** Opens a host for a new chat tab; its sessions start with `startHeldTerminal`. */
  'chatHost.create': { params: NewChatHost; result: ChatHost };
  /** Replaces the tab's `record` while the host is still at `revision`. */
  'chatHost.update': { params: UpdateChatHost; result: ChatHost };
  /** Closes the tab: ends both programs, deletes the host, its `record` and its images. */
  'chatHost.end': { params: ChatHostTarget; result: null };
  /** Keeps a draft's or a waiting message's image with the host. */
  'chatHost.putImage': { params: PutChatHostImage; result: ChatHostImageAdded };
  'chatHost.image': { params: ChatHostImageTarget; result: ChatHostImage };
  'chatHost.dropImage': { params: ChatHostImageTarget; result: null };
  /** Phone remote control: the switch, the connection, the phones; `remote.changed` follows. */
  'remote.status': { params: null; result: RemoteStatus };
  /** Turns phone remote control on or off; pairings stay either way. */
  'remote.setEnabled': { params: SetRemoteEnabled; result: RemoteStatus };
  /** Connects again at once after `replaced`, `retrying` or `keychainFailed`. */
  'remote.reconnect': { params: null; result: null };
  /** A fresh QR code; `qr` is a secret, kept only by the sheet showing it and never logged. */
  'remote.pairBegin': { params: null; result: PairingQr };
  /** Closes the pairing under way, refusing a phone that asked. */
  'remote.pairCancel': { params: null; result: null };
  /** Allows or refuses the phone in `requested`; `paired` or `refused` comes back. */
  'remote.pairAnswer': { params: AnswerPairing; result: PairingView };
  /** Renames a phone here or changes its switches; absent fields stay. */
  'remote.phoneSet': { params: UpdatePairedPhone; result: PairedPhone };
  /** Forgets a phone; `signOut` (手機遺失) also signs it out at the server. */
  'remote.phoneRemove': { params: RemovePairedPhone; result: PairedPhoneRemoved };
  /** What a phone did here lately, newest first, at most 50. */
  'remote.activity': { params: RemoteActivityQuery; result: RemoteActivity[] };
  /** Drops a notice about a phone; the phone stays as it is. */
  'remote.noticeDismiss': { params: PhoneNoticeTarget; result: null };
  /** Has the server sign out the phone a notice names, removing it here first if paired. */
  'remote.phoneSignOut': { params: PhoneNoticeTarget; result: PairedPhoneRemoved };
  /**
   * The chat contract's versions and capabilities, and whether tabs that start now run on the
   * daemon's engine (`engine.isOn`). Until the daemon's chat service is in, every `chat.*` is
   * refused as `invalid_request` with `reason: unsupported`: start the tab as in stage 1.
   */
  'chat.hello': { params: ChatHello; result: ChatHelloAnswer };
  /** Every open conversation, and a page of recent ones. */
  'chat.list': { params: ChatListQuery; result: ChatListPage };
  /** Items before a snapshot's or a page's `earlier`. */
  'chat.items': { params: ChatItemsQuery; result: ChatItemsPage };
  /** An item's whole text, a page at a time. */
  'chat.itemText': { params: ItemTextQuery; result: ItemTextPage };
  /** An item's picture, a chunk at a time. */
  'chat.image': { params: ChatImageQuery; result: ChatImageChunk };
  /** Holds a picture for a later `send` or `chat.start`; its id is good once, for 10 minutes. */
  'chat.addImage': { params: AddChatImage; result: ChatImageAdded };
  /** A new conversation, or a saved one taken up; with `host`, in that chat tab. */
  'chat.start': { params: StartChat; result: ChatStarted };
  /** One action of the person's; the same `key` again within the hour does nothing twice. */
  'chat.command': { params: ChatCommand; result: ChatCommandResult };
  /** The person saw how the conversation stands. */
  'chat.seen': { params: MarkChatSeen; result: null };
  /** What only the desktop shows; `chat.watch` also pushes it as it changes. */
  'chat.desktop': { params: ChatDesktopQuery; result: ChatDesktop };
  'chat.desktopCommand': { params: ChatDesktopCommand; result: null };
  /** One question for the conversation's bridge, answered in the bridge's own lines. */
  'chat.ask': { params: AskChat; result: ChatAskAnswer };
  /** The tasks each live conversation of an account runs now; `chat.tasks` tells the changes. */
  'chat.runningTasks': { params: RunningTasksQuery; result: ChatRunningTasks[] };
}

/**
 * The methods the daemon answers. The desktop shell forwards exactly these; a test in
 * `src-tauri/src/link/forward.rs` checks this list against cm-proto.
 */
export const PROTOCOL_METHODS = [
  'system.status',
  'auth.status',
  'auth.signInOptions',
  'auth.sendCode',
  'auth.register',
  'auth.login',
  'auth.logout',
  'auth.startWebSignIn',
  'auth.cancelWebSignIn',
  'auth.passkeys',
  'auth.removePasskey',
  'auth.addPasskey',
  'auth.identities',
  'profile.update',
  'profile.setAvatar',
  'profile.removeAvatar',
  'update.status',
  'update.check',
  'update.download',
  'update.file',
  'system.snapshot',
  'system.shutdown',
  'system.doctor',
  'system.diskUsage',
  'system.reset',
  'feedback.prepare',
  'feedback.addImage',
  'feedback.removeImage',
  'feedback.submit',
  'feedback.discard',
  'feedback.claudeList',
  'feedback.claudeGet',
  'sharePage.list',
  'sharePage.setEnabled',
  'sharePage.setExpiry',
  'sharePage.delete',
  'instance.list',
  'instance.get',
  'instance.create',
  'instance.update',
  'instance.delete',
  'instance.setAvatar',
  'instance.clearAvatar',
  'instance.avatar',
  'instance.start',
  'instance.stop',
  'instance.restart',
  'instance.stopAll',
  'instance.sessions',
  'instance.usage',
  'instructions.get',
  'instructions.set',
  'ssh.list',
  'ssh.enable',
  'ssh.disable',
  'ssh.test',
  'sshServer.list',
  'sshServer.add',
  'sshServer.update',
  'sshServer.remove',
  'sshServer.setAccess',
  'sshServer.test',
  'sshServer.installKey',
  'sshServer.scanConfig',
  'sshServer.import',
  'sshServer.activity',
  'sshServer.closeForward',
  'conversations.inUse',
  'conversations.origins',
  'conversations.status',
  'conversations.labels',
  'conversations.rename',
  'conversations.pin',
  'conversations.delete',
  'conversations.index',
  'conversations.arrangeProjects',
  'conversations.link',
  'hardware.presets',
  'claude.launchOptions',
  'browser.open',
  'browser.close',
  'browser.status',
  'browser.claudeExtension',
  'browser.localServices.list',
  'browser.localServices.set',
  'browser.localServices.remove',
  'proxy.list',
  'proxy.create',
  'proxy.update',
  'proxy.delete',
  'proxy.test',
  'proxy.testDraft',
  'proxy.parseLink',
  'folder.list',
  'folder.add',
  'folder.setAccess',
  'folder.setReadOnly',
  'folder.remove',
  'folder.refresh',
  'folder.check',
  'folder.workspace',
  'prefs.get',
  'prefs.update',
  'wallpaper.beginUpload',
  'wallpaper.uploadChunk',
  'wallpaper.set',
  'wallpaper.clear',
  'wallpaper.get',
  'shortcuts.status',
  'shortcuts.install',
  'shortcuts.uninstall',
  'backup.create',
  'backup.inspect',
  'backup.restore',
  'account.archive.create',
  'account.archive.inspect',
  'account.archive.import',
  'account.archive.cancel',
  'components.list',
  'components.install',
  'components.cancel',
  'components.remove',
  'login.dismiss',
  'guard.list',
  'guard.restore',
  'port.list',
  'port.interfaces',
  'port.add',
  'port.update',
  'port.remove',
  'mcp.list',
  'mcp.setEnabled',
  'mcp.add',
  'mcp.remove',
  'host.status',
  'host.stop',
  'team.get',
  'team.set',
  'team.jobs',
  'team.pause',
  'team.resume',
  'team.retry',
  'team.cancel',
  'team.reply',
  'team.report',
  'team.clean',
  'team.transcript',
  'team.addImage',
  'team.steer',
  'team.delete',
  'team.adopt',
  'team.notifications',
  'team.notified',
  'team.create',
  'team.update',
  'team.move',
  'team.accept',
  'team.sendBack',
  'team.reassign',
  'team.answer',
  'team.projects',
  'team.setProject',
  'team.reviewPolicy',
  'team.setReviewPolicy',
  'team.setRisk',
  'team.history',
  'team.setFactory',
  'team.watching',
  'team.acceptances',
  'team.rests',
  'team.endRest',
  'team.quota',
  'team.agents',
  'team.detectAgents',
  'team.agentCatalog',
  'team.addAgent',
  'team.updateAgent',
  'team.removeAgent',
  'team.checkAgent',
  'team.agentOptions',
  'team.handoff',
  'team.related',
  'teams.list',
  'teams.create',
  'teams.update',
  'teams.delete',
  'teams.addRole',
  'teams.updateRole',
  'teams.removeRole',
  'teams.moveRole',
  'teams.setRoleImage',
  'teams.roleImage',
  'teams.setMembers',
  'teams.memory',
  'teams.setMemory',
  'teams.projects',
  'teams.setProject',
  'teams.reviewPolicy',
  'teams.setReviewPolicy',
  'teams.createTasks',
  'teams.workers',
  'teams.holdWorker',
  'teams.activity',
  'teams.goals',
  'teams.startGoal',
  'teams.openGoal',
  'teams.updateGoal',
  'teams.profiles',
  'teams.setProfile',
  'teams.setDispatchPolicy',
  'teams.setRoleKinds',
  'teams.suggestions',
  'teams.actOnSuggestion',
  'teams.placeTask',
  'teams.integrations',
  'teams.landGoal',
  'teams.retryMerge',
  'teams.goalMatrices',
  'teams.setGoalMatrix',
  'teams.outcomes',
  'chatHost.list',
  'chatHost.create',
  'chatHost.update',
  'chatHost.end',
  'chatHost.putImage',
  'chatHost.image',
  'chatHost.dropImage',
  'remote.status',
  'remote.setEnabled',
  'remote.reconnect',
  'remote.pairBegin',
  'remote.pairCancel',
  'remote.pairAnswer',
  'remote.phoneSet',
  'remote.phoneRemove',
  'remote.activity',
  'chat.hello',
  'chat.list',
  'chat.items',
  'chat.itemText',
  'chat.image',
  'chat.addImage',
  'chat.start',
  'chat.command',
  'chat.seen',
  'chat.desktop',
  'chat.desktopCommand',
  'chat.ask',
  'chat.runningTasks',
  'remote.noticeDismiss',
  'remote.phoneSignOut',
] as const satisfies readonly (keyof Methods)[];

// Every method must be listed above.
type Unlisted = Exclude<keyof Methods, (typeof PROTOCOL_METHODS)[number]>;
export type MethodName = [Unlisted] extends [never] ? keyof Methods : never;
export type ParamsOf<M extends MethodName> = Methods[M]['params'];
export type ResultOf<M extends MethodName> = Methods[M]['result'];

const protocolMethods: ReadonlySet<string> = new Set(PROTOCOL_METHODS);

/** Whether `method` is one the daemon answers; the shell refuses anything else. */
export function isProtocolMethod(method: string): method is MethodName {
  return protocolMethods.has(method);
}
