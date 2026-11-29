import type { InstanceId, ProxyId } from './types';

/** Cache keys. Daemon events keep these entries current, so they never go stale. */
export const queryKeys = {
  instances: ['instances'] as const,
  /** An account's picture by its version, which changes with the picture: never stale. */
  instanceAvatarRoot: (instance: InstanceId) => ['instanceAvatar', instance] as const,
  instanceAvatar: (instance: InstanceId, version: string) =>
    ['instanceAvatar', instance, version] as const,
  browsers: ['browsers'] as const,
  browser: (instance: InstanceId) => ['browsers', instance] as const,
  browserLocalServices: (instance: InstanceId) => ['browserLocalServices', instance] as const,
  /** Read from the browser's profile on disk when shown: installing it sends no event. */
  claudeExtension: (instance: InstanceId) => ['claudeExtension', instance] as const,
  /** Read from Linux when shown: Claude Code may change the file itself, with no event. */
  claudeInstructions: (instance: InstanceId) => ['claudeInstructions', instance] as const,
  sshAccess: ['sshAccess'] as const,
  /** Registered SSH servers; `sshServer.changed` replaces the whole list. */
  sshServers: ['sshServers'] as const,
  /** What each SSH server is doing, polled while its page shows (kept in daemon memory only). */
  sshActivity: ['sshActivity'] as const,
  /** The hosts of `~/.ssh/config`, read afresh each time the import sheet opens. */
  sshConfigHosts: ['sshConfigHosts'] as const,
  proxies: ['proxies'] as const,
  /** The last check of each proxy, kept by the interface (the daemon has no such list). */
  proxyReports: ['proxyReports'] as const,
  proxyCheck: (proxy: ProxyId) => ['proxyCheck', proxy] as const,
  folders: ['folders'] as const,
  /** Reports the accounts' Claude sent; `feedback.claudeSent` adds each new one. */
  claudeFeedback: ['claudeFeedback'] as const,
  /** What one of them sent: never changes once kept. */
  claudeFeedbackReport: (id: string) => ['claudeFeedback', id] as const,
  /** Published pages and their allowance; `sharePage.changed` says when to read them again. */
  sharePages: ['sharePages'] as const,
  preferences: ['preferences'] as const,
  /** The wallpaper at one size, by its version, which changes with the picture: never stale. */
  wallpaper: (version: string, maxEdge: number) => ['wallpaper', version, maxEdge] as const,
  system: ['system'] as const,
  sessionsRoot: ['sessions'] as const,
  sessions: (instance: InstanceId) => ['sessions', instance] as const,
  progress: ['progress'] as const,
  /** Account copies the company delivers, while they download or import; by delivery id. */
  deliveries: ['deliveries'] as const,
  /** Where these conversations started, asked in one call; that never changes afterwards. */
  conversationOrigins: (sessions: readonly string[]) => ['conversationOrigins', sessions] as const,
  /** The titles and pins of an account's conversations; `conversations.labels` keeps them current. */
  conversationLabelsRoot: ['conversationLabels'] as const,
  conversationLabels: (instance: InstanceId) => ['conversationLabels', instance] as const,
  /** An account's whole conversation list; `conversations.indexChanged` says when to read it again. */
  conversationIndexRoot: ['conversationIndex'] as const,
  conversationIndex: (instance: InstanceId) => ['conversationIndex', instance] as const,
  /** Each account's conversation sync; read while shown, as mounts change with no event. */
  conversationSync: ['conversationSync'] as const,
  /** The latest network sample of a running account; `instance.traffic` keeps it current. */
  trafficRoot: ['traffic'] as const,
  traffic: (instance: InstanceId) => ['traffic', instance] as const,
  /** What a running account costs this computer, with two minutes of history; polled while shown. */
  usageRoot: ['usage'] as const,
  usage: (instance: InstanceId) => ['usage', instance] as const,
  shortcuts: ['shortcuts'] as const,
  components: ['components'] as const,
  logins: ['logins'] as const,
  diskUsage: ['diskUsage'] as const,
  guard: ['guard'] as const,
  /** Read afresh on every visit: Claude Code's settings change outside the app, with no event. */
  mcp: ['mcp'] as const,
  /** The hardware catalog never changes while the app runs. */
  hardwarePresets: ['hardwarePresets'] as const,
  /** The launch options catalog is fixed for as long as the daemon runs. */
  claudeLaunchOptions: ['claudeLaunchOptions'] as const,
  host: ['host'] as const,
  doctor: ['doctor'] as const,
  /** Who is signed in; `auth.changed` keeps it current. */
  auth: ['auth'] as const,
  /**
   * Whether sending a code needs the human check, and which ways of signing in in the browser
   * the server offers; read afresh whenever signing in starts.
   */
  signInOptions: ['signInOptions'] as const,
  /** The signed-in person's passkeys, read whenever shown; no event says they changed. */
  passkeys: ['passkeys'] as const,
  /** The GitHub and Google accounts the signed-in person signed in with. */
  identities: ['identities'] as const,
  /** A newer version of the app; `update.changed` keeps it current. */
  update: ['update'] as const,
  /** Where the app runs from on disk, asked of the shell once per launch. */
  appLocation: ['appLocation'] as const,
  /** Whom an account may hand tasks to; `team.changed` keeps it current. */
  teamRoot: ['team'] as const,
  team: (instance: InstanceId) => ['team', instance] as const,
  /** Tasks handed between accounts, newest first; `team.job` keeps them current. */
  teamJobs: ['teamJobs'] as const,
  teamNotifications: ['teamNotifications'] as const,
  /** Workers resting for now; the `team.rests` event carries the whole list. */
  teamRests: ['teamRests'] as const,
  /** Each helper account's usage; the `team.quota` event carries the whole list. */
  teamQuota: ['teamQuota'] as const,
  /** A finished task's full report; read when opened, as the branch may move on. */
  teamReport: (job: string) => ['teamReport', job] as const,
  /** Agents on this computer; `team.agents` keeps the list current. */
  teamAgents: ['teamAgents'] as const,
  /** Role-based teams (docs/role-teams.md); `teams.changed` and `teams.removed` keep it. */
  teams: ['teams'] as const,
  /** A team's goals; `teams.goal` keeps them current. */
  teamGoals: (team: string) => ['teamGoals', team] as const,
  teamMemory: (team: string) => ['teamMemory', team] as const,
  /** Every member of every team; the `teams.workers` event carries the whole list. */
  teamWorkers: ['teamWorkers'] as const,
  /** The latest page of a team's activity feed; `teams.activity` appends to it. */
  teamActivity: (team: string) => ['teamActivity', team] as const,
  teamJobActivity: (team: string, job: string) => ['teamJobActivity', team, job] as const,
  teamHandoff: (job: string) => ['teamHandoff', job] as const,
  teamJobHistory: (job: string) => ['teamJobHistory', job] as const,
  teamRelated: (job: string) => ['teamRelated', job] as const,
  teamRoleImage: (team: string, role: string, version: string) =>
    ['teamRoleImage', team, role, version] as const,
  /** Every account's and agent's strengths and cost; the `teams.profiles` event replaces it. */
  teamProfiles: ['teamProfiles'] as const,
  /** A team's open suggestion cards and those decided lately; `teams.suggestion` keeps them. */
  teamSuggestions: (team: string) => ['teamSuggestions', team] as const,
  /** A team's projects with their checks, and how often its 監工 is woken for review. */
  teamsProjects: (team: string) => ['teamsProjects', team] as const,
  teamsReviewPolicy: (team: string) => ['teamsReviewPolicy', team] as const,
  /**
   * A team's goals' integration branches with their merge queues; `teams.integration` keeps each
   * current. Null where the daemon predates them (docs/team-dispatch.md, phase 2).
   */
  teamIntegrations: (team: string) => ['teamIntegrations', team] as const,
  /**
   * A team's goals' acceptance matrices with their latest results; `teams.goalMatrix` keeps each
   * current. Null where the daemon predates them (docs/team-dispatch.md, phase 3).
   */
  teamGoalMatrices: (team: string) => ['teamGoalMatrices', team] as const,
  /** A team's members' records (成績), read when a member's popover opens and after a task ends. */
  teamOutcomes: (team: string) => ['teamOutcomes', team] as const,
  agentOptions: (kind: string, program: string) => ['agentOptions', kind, program] as const,
  /** Agent programs on PATH, looked for afresh each time the add sheet opens. */
  teamDetected: ['teamDetected'] as const,
  /** The agent CLIs the daemon can run; fixed for as long as the daemon runs. */
  agentCatalog: ['agentCatalog'] as const,
};
