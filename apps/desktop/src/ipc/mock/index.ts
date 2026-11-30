import { isWithin } from '@/lib/paths';
import type { DaemonClient, TerminalHandlers } from '../client';
import { provideDesktopApp } from '../desktopApp';
import { apiError, DaemonError } from '../errors';
import type { MethodName, Methods, ParamsOf, ResultOf } from '../methods';
import type { ApiError, AttachParams, SessionInfo } from '../types';
import { MockArchives } from './accountArchives';
import { MockAppLocation } from './appLocation';
import { AppStreams } from './appStreams';
import { MockAuth } from './auth/mockAuth';
import { createAuthState } from './auth/session';
import { avatarHandlers } from './avatars';
import { browserHandlers } from './browserHandlers';
import { browserLocalServiceHandlers } from './browserLocalServices';
import { MockChatHosts } from './chatHosts';
import { chatHandlers, MockChatEngineSwitch, refuseWatch } from './chatService';
import { MockChatSwitches } from './chatSwitches';
import { claudeOptionHandlers } from './claudeOptions';
import { claudeReportsOf } from './claudeReports';
import { MockCli } from './cli';
import { componentHandlers } from './componentHandlers';
import { conversationIndexHandlers } from './conversationIndex';
import { conversationHandlers } from './conversations';
import { copyRefusal } from './copyRestriction';
import { MockDeliveries } from './deliveries';
import { desktopAppModeFromUrl, MockDesktopApp } from './desktopApp';
import { feedbackHandlers } from './feedback';
import { createInitialState, ids } from './fixtures';
import { folderHandlers } from './folderHandlers';
import { createMockHost, type MockHost } from './host';
import { instanceHandlers } from './instanceHandlers';
import { instructionHandlers } from './instructions';
import { Lifecycle } from './lifecycle';
import { tailLogs } from './logs';
import { mcpHandlers } from './mcp';
import { MockOrganization } from './organization';
import { MockPhoneChats, phoneChatFromUrl } from './phoneChats';
import { portHandlers } from './ports';
import { reportProxyHealth } from './proxyChecks';
import { proxyHandlers } from './proxyHandlers';
import { MockRemote, phoneRemoteFromUrl } from './remote';
import { MockResumedChats, resumedChatFromUrl } from './resumedChats';
import { MockRuntime, type RuntimeOptions } from './runtime';
import { createScenarios, type MockScenarios } from './scenarios';
import { MockSharePages, sharePagesMode } from './sharePages';
import { shortcutHandlers } from './shortcuts';
import { sshAccessHandlers } from './sshAccess';
import { MockSshServers } from './sshServers';
import { systemHandlers } from './systemHandlers';
import { teamOf } from './team';
import { quotaOf, sampleQuota } from './teamQuota';
import { restsOf, sampleRests } from './teamRests';
import { teamsOf } from './teams';
import { teamsChecksOf } from './teams/checks';
import { leadChatsOf } from './teams/leadChats';
import { attachTerminal } from './terminal';
import { MockTraffic } from './traffic';
import { MockUpdates } from './updates';
import { usageHandlers } from './usage';
import { wallpaperHandlers } from './wallpaper';
import { MockWorktrees } from './worktrees';

type AnyHandler = (params: unknown) => unknown;

/** How long a relaunched app takes to connect again. */
const RELAUNCH_CONNECT_MS = 400;

/** The mock's chat hosts, and the window going and coming back around them. */
export interface MockChatHostControls {
  hosts: MockChatHosts;
  /**
   * The window goes, as when the app quits or the page reloads: held programs go on unwatched,
   * the window's other sessions end, and the connection drops.
   */
  leaveApp(): void;
  /** The app is open again and connects. */
  returnApp(milliseconds?: number): void;
  /**
   * The window's connection to the background service breaks and comes back: the held chats'
   * streams break with it (`disconnected`), their programs go on.
   */
  breakConnection(milliseconds?: number): void;
  /** The accounts stop, as when they idle out while the app is closed. */
  stopAccounts(instances: readonly string[]): Promise<void>;
}

export interface MockConnection {
  client: DaemonClient;
  host: MockHost;
  scenarios: MockScenarios;
  chatHosts: MockChatHostControls;
  /** Claude Desktop in the accounts' Linux, as the shell would report it. */
  desktopApp: MockDesktopApp;
  dispose(): void;
}

let current: MockConnection | null = null;

/** The running mock's development controls, for the /dev/styles page. */
export function mockScenarios(): MockScenarios | null {
  return current?.scenarios ?? null;
}

/** The running mock's chat hosts, for simulating the app quitting and coming back. */
export function mockChatHosts(): MockChatHostControls | null {
  return current?.chatHosts ?? null;
}

function startLife(runtime: MockRuntime, lifecycle: Lifecycle): void {
  const clientA = runtime.state.instances.find((entry) => entry.instance.id === ids.clientA);
  if (clientA?.status.state.kind === 'starting') {
    runtime.schedule(2600, () => void lifecycle.start(clientA, 'checkingProxy'));
  }

  let extra: SessionInfo | null = null;
  runtime.schedule(18_000, () => {
    const personal = runtime.state.instances.find((entry) => entry.instance.id === ids.personal);
    if (personal?.status.state.kind !== 'running') return;
    extra = {
      id: crypto.randomUUID(),
      instance: ids.personal,
      kind: 'claude',
      client: 'cli',
      cwd: '/Users/me/Developer/app',
      origin: 'ttys007',
      startedAt: runtime.timestamp(),
    };
    runtime.state.sessions.push(extra);
    runtime.emit({ event: 'session.opened', data: structuredClone(extra) });
    runtime.setStatus(personal, { sessions: runtime.sessionCount(ids.personal) });
  });
  runtime.schedule(52_000, () => {
    const session = extra;
    if (!session || !runtime.state.sessions.includes(session)) return;
    runtime.state.sessions = runtime.state.sessions.filter((other) => other !== session);
    runtime.emit({
      event: 'session.closed',
      data: { instance: session.instance, session: session.id },
    });
    const personal = runtime.state.instances.find((entry) => entry.instance.id === ids.personal);
    if (personal) runtime.setStatus(personal, { sessions: runtime.sessionCount(ids.personal) });
  });

  const recheck = () => {
    for (const entry of runtime.state.instances) reportProxyHealth(runtime, entry);
    runtime.schedule(60_000, recheck);
  };
  runtime.schedule(60_000, recheck);
}

/** Handlers of a program nobody watches until a window attaches to it. */
const QUIET: TerminalHandlers = { onEvent: () => {}, onData: () => {} };

export function createMockConnection(options: Partial<RuntimeOptions> = {}): MockConnection {
  const runtime = new MockRuntime(createInitialState(), {
    live: options.live ?? true,
    latency: options.latency ?? 140,
    browserTestMode: options.browserTestMode ?? false,
    sampleConversations: options.sampleConversations ?? options.live ?? true,
    phoneChat: options.phoneChat ?? phoneChatFromUrl(),
    oldCollaboration: options.oldCollaboration ?? false,
  });
  const traffic = new MockTraffic(runtime);
  const lifecycle = new Lifecycle(runtime, traffic);
  const auth = new MockAuth(runtime, lifecycle, createAuthState());
  lifecycle.startGuard = (entry): ApiError | null => auth.startRefusal() ?? copyRefusal(entry);
  const location = new MockAppLocation(runtime, lifecycle);
  // `?launchBlocked` previews a launch the shell refused to start, from Downloads by default;
  // `=home`, `=busy`, `=other`, `=unreachable`, `=open`, `=reopen` and `=manual` the other cases.
  const blockedPreview =
    typeof window === 'undefined'
      ? null
      : new URLSearchParams(window.location.search).get('launchBlocked');
  if (blockedPreview !== null) location.blockLaunch(blockedPreview);
  const updates = new MockUpdates(runtime, lifecycle, location);
  const organization = new MockOrganization();
  const cli = new MockCli();
  const chatSwitches = new MockChatSwitches();
  const chatEngine = new MockChatEngineSwitch(() => runtime.state.preferences.chatEngine ?? 'auto');
  const sshServers = new MockSshServers(runtime);
  const worktrees = new MockWorktrees(
    (path) => runtime.state.folders.find((folder) => isWithin(path, folder.path))?.path ?? null,
  );
  const archives = new MockArchives(runtime);
  const sharePages = new MockSharePages(runtime, () => auth.status(), sharePagesMode());
  const remote = new MockRemote(runtime, () => auth.status(), phoneRemoteFromUrl());
  const openSession = (params: AttachParams, terminalHandlers: TerminalHandlers) =>
    attachTerminal(
      runtime,
      lifecycle,
      organization,
      worktrees,
      cli,
      chatSwitches,
      params,
      terminalHandlers,
    );
  const chatHosts = new MockChatHosts(runtime, openSession, () => host.appVersion);
  const phoneChats = new MockPhoneChats(
    runtime,
    runtime.options.phoneChat ?? 'off',
    () => host.appVersion,
  );
  const streams = new AppStreams();
  const system = systemHandlers(runtime, lifecycle, () => chatHosts.removeAccount(null));
  const handlers = {
    ...chatHosts.handlers(),
    ...archives.handlers(),
    ...browserHandlers(runtime),
    ...browserLocalServiceHandlers(runtime),
    ...claudeOptionHandlers(runtime),
    ...instanceHandlers(runtime, lifecycle, (instance) => chatHosts.removeAccount(instance)),
    ...usageHandlers(runtime),
    ...avatarHandlers(runtime),
    ...wallpaperHandlers(runtime),
    ...proxyHandlers(runtime),
    ...folderHandlers(runtime),
    ...system,
    // Removing all data voids every pairing, as signing out does.
    'system.reset': async (params: ParamsOf<'system.reset'>) => {
      const result = await system['system.reset']?.(params);
      remote.forget();
      return result;
    },
    ...remote.handlers(),
    ...feedbackHandlers(runtime),
    ...claudeReportsOf(runtime).handlers(),
    ...sharePages.handlers(),
    ...restsOf(runtime).handlers(),
    ...quotaOf(runtime).handlers(),
    ...componentHandlers(runtime),
    ...shortcutHandlers(runtime),
    ...mcpHandlers(runtime),
    ...portHandlers(runtime),
    ...instructionHandlers(runtime),
    ...sshAccessHandlers(runtime),
    ...sshServers.handlers(),
    ...conversationHandlers(runtime),
    ...conversationIndexHandlers(runtime),
    ...teamOf(runtime).handlers(),
    ...teamsOf(runtime).handlers(),
    ...teamsChecksOf(runtime).handlers(),
    ...auth.handlers(),
    ...updates.handlers(),
    ...chatHandlers(chatEngine),
  } as Partial<Record<MethodName, AnyHandler>>;
  Object.assign(handlers, phoneChats.handlers({ ...handlers }));
  const resumedChats = new MockResumedChats(
    runtime,
    resumedChatFromUrl(),
    (host, instance, cwd, session) => {
      const params: AttachParams = {
        instance,
        program: { claude: { args: ['--resume', session] } },
        cwd,
        tty: { cols: 100, rows: 30, term: 'xterm-256color' },
        env: { colorterm: 'truecolor', termProgram: 'ClaudeManager', termProgramVersion: '1.0.0' },
        origin: 'Claude Manager',
        clipboard: true,
      };
      chatHosts.startHeld(params, { id: host, role: 'terminal' }, QUIET);
    },
  );
  Object.assign(handlers, resumedChats.handlers({ ...handlers }));
  // The 監工 main conversations run on the daemon's engine whatever the engine switch says.
  const leadChats = leadChatsOf(runtime);
  Object.assign(handlers, leadChats.handlers({ ...handlers }));

  const waitForConnection = () =>
    new Promise<void>((resolve) => {
      const stop = runtime.onConnectionChange((state) => {
        if (state === 'connected') {
          stop();
          resolve();
        }
      });
    });

  const client: DaemonClient = {
    async call<M extends MethodName>(method: M, params: ParamsOf<M>): Promise<ResultOf<M>> {
      const state = runtime.connectionState();
      if (state === 'connecting') await waitForConnection();
      else if (state === 'reconnecting' || state === 'waitingForKeychain') {
        throw new DaemonError(apiError('disconnected', 'the connection to the daemon was lost'));
      }
      const handler = handlers[method];
      if (!handler) {
        throw new DaemonError(apiError('invalid_request', `unknown method ${method}`));
      }
      const latency = runtime.options.latency;
      if (latency > 0) await runtime.sleep(latency * (0.7 + Math.random() * 0.8));
      auth.guard(method);
      const result = await handler(structuredClone(params));
      return structuredClone(result) as Methods[M]['result'];
    },
    subscribe: (listener) => runtime.subscribe(listener),
    onConnectionChange: (listener) => runtime.onConnectionChange(listener),
    connectionState: () => runtime.connectionState(),
    attachTerminal: (params, terminalHandlers) =>
      streams.track((tracked) => openSession(params, tracked), terminalHandlers),
    attachSshTerminal: (params, terminalHandlers) =>
      streams.track((tracked) => sshServers.attachTerminal(params, tracked), terminalHandlers),
    startHeldTerminal: (params, slot, terminalHandlers) =>
      chatHosts.startHeld(params, slot, terminalHandlers),
    attachChatHost: (params, terminalHandlers) =>
      leadChats.attachTerminal(params.host, terminalHandlers) ??
      chatHosts.attach(params, terminalHandlers),
    watchChat: (params, watchHandlers) =>
      leadChats.watch(params, watchHandlers) ??
      resumedChats.watch(params, watchHandlers) ??
      refuseWatch(runtime, watchHandlers),
    tailLogs: (params, onLine) => tailLogs(runtime, params, onLine),
  };

  const host = createMockHost({
    stopAll: async () => {
      await client.call('instance.stopAll', { force: true });
    },
    installUpdate: () => updates.install(),
    live: runtime.options.live,
    appLocation: () => location.current(),
    moveToApplications: () => location.move(),
    launchBlocked: () => location.launchBlocked(),
    launchBlockedService: () => location.launchBlockedService(),
  });
  const desktopApp = new MockDesktopApp(
    runtime,
    (instance) => client.call('instance.start', { instance, wait: true }),
    desktopAppModeFromUrl(),
  );
  provideDesktopApp(host, desktopApp);
  const scenarios = createScenarios(
    runtime,
    lifecycle,
    host,
    auth,
    updates,
    traffic,
    organization,
    worktrees,
    cli,
    chatSwitches,
    new MockDeliveries(runtime),
    archives,
    (instance, url) => client.call('browser.open', { instance, url }),
    sharePages,
    remote,
    chatHosts,
    chatEngine,
  );

  runtime.schedule(runtime.options.live ? 220 : 0, () => runtime.setConnection('connected'));
  if (runtime.options.live) {
    startLife(runtime, lifecycle);
    restsOf(runtime).set(sampleRests(runtime.now()));
    quotaOf(runtime).set(sampleQuota(runtime.now()));
    traffic.start();
    sshServers.start();
  }

  const connection: MockConnection = {
    client,
    host,
    scenarios,
    desktopApp,
    chatHosts: {
      hosts: chatHosts,
      leaveApp: () => {
        chatHosts.dropViewers();
        streams.closeAll();
        runtime.setConnection('reconnecting');
      },
      returnApp: (milliseconds = RELAUNCH_CONNECT_MS) => {
        runtime.schedule(milliseconds, () => runtime.setConnection('connected'));
      },
      breakConnection: (milliseconds = RELAUNCH_CONNECT_MS) => {
        chatHosts.breakViewers();
        runtime.setConnection('reconnecting');
        runtime.schedule(milliseconds, () => runtime.setConnection('connected'));
      },
      stopAccounts: async (instances) => {
        const entries = runtime.state.instances.filter((entry) =>
          instances.includes(entry.instance.id),
        );
        await Promise.all(entries.map((entry) => lifecycle.stop(entry, true)));
      },
    },
    dispose: () => {
      runtime.dispose();
      if (current === connection) current = null;
    },
  };
  current = connection;
  return connection;
}
