import { useTerminalStore } from '@/features/terminal/terminalStore';
import { abandonAnswers, routeAnswer, settleAnswer, settleImage } from './bridgeAnswers';
import { bridges, folders, send } from './bridgeRegistry';
import { type BridgeClient, type BridgeOpening, openBridgeStream } from './bridgeStream';
import type { ChatMode } from './chatModel';
import { useChatStore } from './chatStore';
import { CHAT_PROTOCOL, isSupportedCli } from './cliSupport';
import { forgetDraft } from './draft/draftStore';
import { BRIDGE_LOADER, BRIDGE_SOURCE, PLUGIN_FILES } from './guestFiles';
import {
  abandonHistoryRequests,
  adoptResumeRequest,
  beginHistoryRequest,
  forgetHistory,
  receiveHistory,
  useHistoryStore,
} from './history/historyStore';
import { takeHostEnded } from './hosting/hostEnded';
import { noteRecordChange } from './hosting/recordSignals';
import { heldHostOf } from './hosting/seamState';
import { effortArgs, launchArgs, launchSettings, modelArgs } from './launchMode';
import { isEffort } from './modelCatalog';
import { forgetOrgNotices } from './org/orgNoticeStore';
import { holdOwnSession } from './ownSession';
import { readFolderPrefs } from './prefs/folderPrefs';
import { rememberSessionEffort, sessionEffortOf } from './prefs/sessionEffort';
import {
  type AppRequestKind,
  type BridgeMessage,
  type ChatEvent,
  parseBridgeLine,
  type ReadyMessage,
} from './protocol';
import { logChatTab } from './sessionLog';
import { askSessionTitle, isTitleAnswer, receiveSessionTitle } from './sessionTitle';
import {
  dropAsked,
  followSubSessionEvent,
  forgetSubSessions,
  takeAppRequest,
  takeStartRequest,
} from './subSession/subSessionActions';
import { followSubSessions } from './subSession/subSessionLinks';
import { forgetTasksPanel } from './tasks/tasksPanelStore';
import { forgetDaemonChat } from './viewer/daemonLeave';
import { forgetCloseAsk } from './worktree/worktreeClose';
import {
  forgetLaunch,
  noteLaunchEvent,
  peekLaunchChoice,
  takeLaunchChoice,
} from './worktree/worktreeLaunch';
import type { WorktreeLaunch } from './worktree/worktreeModel';
import { worktreeArgs, worktreeSettings } from './worktree/worktreeName';
import {
  abandonWorktreeRequests,
  askWorktree,
  type BridgePort,
  receiveWorktree,
  removalsOn,
  type WorktreeAnswer,
  type WorktreeQuestion,
} from './worktree/worktreeRequests';
import {
  beginWorktrees,
  followHello,
  followSession,
  forgetWorktrees,
} from './worktree/worktreeSession';

export {
  answerQuestion,
  answerRequest,
  answerWithOption,
  escapeChat,
  reconnectMcp,
  refreshContext,
  refreshMcp,
  refreshUsage,
  rememberChoice,
  requestUltracode,
  showChatPane,
  stopTurn,
} from './bridgeActions';
export {
  type FillOutcome,
  fillPrompt,
  type Question,
  requestAnswer,
  uploadImage,
} from './bridgeAnswers';
export { send, tabFolder } from './bridgeRegistry';

/** A bridge not ready by then starts the tab as a plain terminal. The account may be booting. */
const READY_TIMEOUT_MS = 180_000;
/** The reasoning effort a new tab starts with: Extra. */
export const DEFAULT_EFFORT = 'xhigh';
/** A prompt handed over that starts no turn by then counts as ended, so nothing stays stuck. */
const HANDOVER_TIMEOUT_MS = 20_000;

export interface BridgeTarget {
  client: BridgeClient;
  instance: string;
}

/** What a tab's `claude` was started with, kept in the chat's record for when the app returns. */
export interface ChatLaunch {
  resume: string | null;
  fork: boolean;
  /** The id a new conversation was to start under. */
  claim: string | null;
  mode: ChatMode | null;
  worktree: WorktreeLaunch | null;
  /** What `--model` and `--effort` started it on; absent until its bridge was ready. */
  model?: string | null;
  effort?: string | null;
}

/**
 * How a line of the bridge is taken: `live` as it comes; `missed`, replayed but new to the app
 * (it came while the app was away), as live but for what the rejoin asks again once live; `seen`,
 * replayed and already taken in before, for the state it leaves alone.
 */
export type LinePhase = 'live' | 'missed' | 'seen';

/** A tab's bridge as a rejoin drives it. */
export interface ChatLink {
  handle(message: BridgeMessage, phase: LinePhase): void;
  /** Requests from Claude to the app the replay left unanswered; each is handed out once. */
  takeOpenAppRequests(): { id: string; kind: AppRequestKind; input: unknown }[];
}

/** Watching a held bridge again: `rehydrate.ts` decides how each replayed line is taken. */
export interface Rejoin {
  host: string;
  /** Claude was never started for the tab: its bridge's `ready` starts it, as for a new tab. */
  startsClaude: boolean;
  onLine(message: BridgeMessage, seq: number, link: ChatLink): void;
  onReplay(from: number, link: ChatLink): void;
  onLive(link: ChatLink): void;
}

const handoverTimers = new Map<string, number>();
const launches = new Map<string, ChatLaunch>();
/** The last line of each held bridge the tab has taken in. */
const seenSeqs = new Map<string, number>();

function randomHex(bytes: number): string {
  return Array.from(crypto.getRandomValues(new Uint8Array(bytes)), (byte) =>
    byte.toString(16).padStart(2, '0'),
  ).join('');
}

function claudeArgs(
  ready: ReadyMessage,
  mode: ChatMode | undefined,
  worktree: WorktreeLaunch | undefined,
  model: string | null,
  effort: string | null,
): string[] {
  return [
    // An organization that seats the plugin itself blocks a second copy handed over here.
    ...(ready.pluginDir === null ? [] : ['--plugin-dir', ready.pluginDir]),
    '--settings',
    JSON.stringify({
      ...launchSettings(mode),
      ...worktreeSettings(worktree),
      env: { CM_RENDEZVOUS: ready.rendezvous },
    }),
    ...modelArgs(model),
    ...effortArgs(effort),
    ...launchArgs(mode),
  ];
}

/**
 * The model a tab's `claude` starts on, for its session alone: the one the tab it came from named,
 * in that spelling. Otherwise none: the CLI starts on its own default, which `/model` keeps (the
 * menu says new conversations go on with a pick), and a resumed conversation on its own model.
 */
export function launchModel(tabId: string): string | null {
  const carried = peekLaunchChoice(tabId)?.model ?? null;
  return modelArgs(carried).length > 0 ? carried : null;
}

/**
 * The effort a tab's `claude` starts at, for its session alone: the one the conversation ran at in
 * the tab it moved from, else the one the session it takes up last ran at (`--effort` lasts one
 * launch), else the folder's, else Extra.
 */
export function launchEffort(
  tabId: string,
  instance: string,
  cwd: string,
  session: string | undefined,
): string {
  const carried = peekLaunchChoice(tabId)?.effort ?? null;
  if (isEffort(carried)) return carried;
  const ranAt = sessionEffortOf(session);
  if (isEffort(ranAt)) return ranAt;
  const remembered = readFolderPrefs(instance, cwd).effort;
  return isEffort(remembered) ? remembered : DEFAULT_EFFORT;
}

/**
 * How `claude` takes up a saved session: writing on in it, or as a new one that starts from its
 * past and leaves it as it was (`fork`). With none to take up, a new conversation starts under
 * `newSession` when one is given, so its id is known before the CLI writes it.
 */
export function resumeArgs(
  resume: string | undefined,
  fork = false,
  newSession?: string,
): string[] {
  if (!resume) return newSession ? ['--session-id', newSession] : [];
  return fork ? ['--resume', resume, '--fork-session'] : ['--resume', resume];
}

/** Keeps the effort the tab's session runs at now, for the next time it is started. */
function noteSessionEffort(tabId: string): void {
  const chat = useChatStore.getState().chats[tabId];
  if (chat) rememberSessionEffort(chat.sessionId, chat.effort);
}

/** What the tab's `claude` was started with; null for a tab with no chat. */
export function launchOf(tabId: string): ChatLaunch | null {
  return launches.get(tabId) ?? null;
}

/** The last line of the tab's held bridge the app has taken in; 0 before any. */
export function seenSeqOf(tabId: string): number {
  return seenSeqs.get(tabId) ?? 0;
}

/** The tab's bridge outlives this window: the daemon holds it. */
export function isHeldBridge(tabId: string): boolean {
  return bridges.get(tabId)?.stream.isHeld === true;
}

/**
 * Starts the tab's bridge, or returns the one already starting, and resolves to the arguments
 * its `claude` takes, started in `mode` when one is given and in `worktree` when one is. A tab
 * with no session to take up starts its conversation under `newSession`, or takes that session up
 * when the bridge finds the CLI already wrote it (said in the plain terminal, or before the app
 * heard of it). Any failure leaves an ordinary terminal in the CLI's own mode, still in that
 * worktree: this never rejects. A tab the daemon holds starts its bridge held, so it outlives
 * the app.
 */
export function startChatBridge(
  tabId: string,
  target: BridgeTarget,
  cwd: string,
  resume?: string,
  mode?: ChatMode,
  worktree?: WorktreeLaunch,
  fork?: boolean,
  newSession?: string,
): Promise<string[]> {
  const existing = bridges.get(tabId);
  if (existing) return existing.args;
  // A tab started without a mode starts in the one last picked in this folder.
  const launchMode = mode ?? readFolderPrefs(target.instance, cwd).mode ?? undefined;
  beginChat(tabId, target, cwd, launchMode);
  // It carries on a conversation that stopped while the app was away: the conversation says why.
  const endedBy = takeHostEnded(tabId);
  if (endedBy) useChatStore.getState().notify(tabId, 'host_ended', endedBy, Date.now());
  const claim = resume ? undefined : newSession;
  const launch: ChatLaunch = {
    resume: resume ?? null,
    fork: fork === true,
    claim: claim ?? null,
    mode: launchMode ?? null,
    worktree: worktree ?? null,
  };
  const params = {
    instance: target.instance,
    program: { shell: { argv: ['python3', '-I', '-c', BRIDGE_LOADER] } },
    cwd,
    tty: null,
    env: { colorterm: null, termProgram: null, termProgramVersion: null },
    origin: 'Claude Manager',
    clipboard: false,
  };
  return openLink(tabId, target, cwd, launch, { kind: 'start', params, host: heldHostOf(tabId) });
}

/**
 * Watches a held bridge again, for a tab put back after the app came back: its chat starts over
 * from the replay, as `rejoin` takes each line. Resolves to `claude`'s arguments only when the
 * rejoin starts it.
 */
export function rejoinChatBridge(
  tabId: string,
  target: BridgeTarget,
  cwd: string,
  launch: ChatLaunch,
  rejoin: Rejoin,
): Promise<string[]> {
  const existing = bridges.get(tabId);
  if (existing) return existing.args;
  beginChat(tabId, target, cwd, launch.mode ?? undefined);
  return openLink(tabId, target, cwd, launch, { kind: 'rejoin', host: rejoin.host }, rejoin);
}

function beginChat(
  tabId: string,
  target: BridgeTarget,
  cwd: string,
  mode: ChatMode | undefined,
): void {
  folders.set(tabId, { instance: target.instance, cwd });
  endHandover(tabId);
  followSubSessions();
  useChatStore.getState().begin(tabId, mode);
  beginWorktrees(tabId, cwd);
}

function openLink(
  tabId: string,
  target: BridgeTarget,
  cwd: string,
  launch: ChatLaunch,
  opening: BridgeOpening,
  rejoin: Rejoin | null = null,
): Promise<string[]> {
  const store = useChatStore.getState();
  launches.set(tabId, launch);
  seenSeqs.delete(tabId);
  const resume = launch.resume ?? undefined;
  const claim = launch.claim ?? undefined;
  const launchMode = launch.mode ?? undefined;
  const worktree = launch.worktree ?? undefined;
  // `--worktree` goes last, so a name it lacks cannot be taken from another argument.
  const plainArgs = [...resumeArgs(resume, launch.fork, claim), ...worktreeArgs(worktree)];
  const startsClaude = rejoin?.startsClaude ?? true;

  let settle: (args: string[]) => void = () => {};
  const args = new Promise<string[]>((resolve) => {
    settle = resolve;
  });
  let isReady = false;
  let timer = 0;
  /** A replayed `ready` took up a session: the replayed answer to its read seeds the history. */
  let awaitedResume: string | null = null;
  const openAppRequests = new Map<string, { kind: AppRequestKind; input: unknown }>();
  let isClosed = false;
  const port: BridgePort = {
    send: (command) => stream.write(`${JSON.stringify(command)}\n`),
    close: () => {
      if (isClosed) return;
      isClosed = true;
      abandonWorktreeRequests(port);
      stream.close();
    },
  };
  const isCurrent = () => bridges.get(tabId)?.port === port;
  const stop = (
    reason: 'bridge_failed' | 'bridge_ended' | 'cli_unsupported' | 'plugin_mismatch',
  ) => {
    if (!isCurrent()) return;
    logChatTab(tabId, 'a chat tab fell back to the terminal', { reason });
    bridges.delete(tabId);
    window.clearTimeout(timer);
    endHandover(tabId);
    port.close();
    abandonAnswers(tabId);
    store.fallBack(tabId, reason);
    settle(plainArgs);
  };

  const onReady = (message: ReadyMessage, phase: LinePhase) => {
    isReady = true;
    window.clearTimeout(timer);
    if (!isSupportedCli(message.cli)) {
      stop('cli_unsupported');
      return;
    }
    store.waitForPlugin(tabId, message.cli);
    store.receive(tabId, message);
    // The conversation it was to start exists already: it is taken up, where it went on.
    if (claim && message.claimed) {
      useTerminalStore.getState().holdSession(tabId, claim);
      logChatTab(tabId, 'a chat tab takes up the session it started');
    }
    const taken = resume ?? (claim && message.claimed ? claim : undefined);
    if (launch.effort === undefined) {
      launch.effort = launchEffort(tabId, target.instance, cwd, taken);
      launch.model = launchModel(tabId);
      noteRecordChange(tabId, true);
    }
    if (taken) {
      store.expectHistory(tabId);
      if (phase === 'seen') {
        awaitedResume = taken;
      } else {
        send(tabId, {
          type: 'read_session',
          requestId: beginHistoryRequest(tabId, 'resume', taken),
          id: taken,
        });
      }
    }
    // Its `claude` already runs when a rejoin replays this: the tab only watches it again.
    if (!startsClaude) return;
    settle([
      ...claudeArgs(message, launchMode, worktree, launch.model ?? null, launch.effort ?? null),
      ...(taken === resume
        ? plainArgs
        : // A resumed session goes back to its worktree by itself.
          resumeArgs(taken)),
    ]);
  };

  const onEvent = (message: Extract<BridgeMessage, { type: 'event' }>, phase: LinePhase) => {
    const event = routeAnswer(tabId, message.event, phase !== 'seen');
    store.receive(tabId, event === message.event ? message : { type: 'event', event });
    // The row is in the session's file by then, so starting the tab again finds it.
    if (event.kind === 'user_ref' || event.kind === 'turn_start') holdOwnSession(tabId);
    if (event.kind === 'effort' || event.kind === 'model' || event.kind === 'turn_start') {
      noteSessionEffort(tabId);
    }
    if (phase === 'seen') return;
    // What a rejoin asks again once live (worktrees, the title, what waits) waits for that.
    if (phase === 'live') followSession(tabId, message.event);
    noteLaunchEvent(tabId, message.event.kind);
    if (phase === 'live') followTurn(tabId, message.event);
    followSubSessionEvent(tabId, message.event);
  };

  const handle = (message: BridgeMessage, phase: LinePhase) => {
    switch (message.type) {
      case 'repo_info':
      case 'worktree_list':
      case 'worktree_status':
      case 'worktree_removed':
      case 'worktree_ignored':
      case 'worktree_released':
      case 'worktree_failed':
        receiveWorktree(port, message);
        return;
    }
    // A bridge kept only to finish a removal has nothing else to tell a tab.
    if (!isCurrent()) return;
    const isSeen = phase === 'seen';
    switch (message.type) {
      case 'ready':
        onReady(message, phase);
        return;
      case 'failed':
        stop('bridge_failed');
        return;
      case 'hello':
        if (message.protocol !== CHAT_PROTOCOL || !isSupportedCli(message.cli)) {
          stop('plugin_mismatch');
          return;
        }
        // The plugin reads the saved default; `--effort` is what the session took.
        store.activate(
          tabId,
          message.cli,
          message.model,
          launch.effort ?? message.effort,
          message.session,
        );
        store.receive(tabId, message);
        noteSessionEffort(tabId);
        store.setPickedModel(tabId, launch.model ?? null);
        // What the tab it moved from chose went on the command line.
        takeLaunchChoice(tabId);
        noteRecordChange(tabId);
        if (phase !== 'live') return;
        askSessionState(tabId);
        followHello(tabId, message.baseRef);
        return;
      case 'image_saved':
      case 'image_failed':
        if (!isSeen) settleImage(tabId, message);
        return;
      case 'files':
      case 'files_failed':
        if (!isSeen) settleAnswer(tabId, 'list_files', message.requestId, message);
        return;
      case 'notes_folder':
      case 'notes_failed':
        if (!isSeen) settleAnswer(tabId, 'notes_folder', message.requestId, message);
        return;
      case 'session_title':
        receiveSessionTitle(tabId, message);
        return;
      case 'history_list':
      case 'history_chunk':
      case 'history_end':
      case 'history_image_chunk':
      case 'history_image_end':
      case 'session_copied':
      case 'history_failed':
        if (isTitleAnswer(message)) return;
        if (
          awaitedResume !== null &&
          (message.type === 'history_chunk' ||
            message.type === 'history_end' ||
            message.type === 'history_failed')
        ) {
          adoptResumeRequest(tabId, message.requestId, awaitedResume);
          awaitedResume = null;
        }
        receiveHistory(tabId, message);
        return;
      case 'event':
        onEvent(message, phase);
        return;
      case 'permission':
        store.receive(tabId, message);
        // One the app took in before was checked then; a rejoin puts its card back as it was.
        if (message.kind === 'session' && !isSeen) {
          takeStartRequest(tabId, message.id, message.input);
        }
        return;
      case 'permission_cancel':
        dropAsked(tabId, message.id);
        openAppRequests.delete(message.id);
        store.receive(tabId, message);
        return;
      case 'app_request':
        if (isSeen) openAppRequests.set(message.id, { kind: message.kind, input: message.input });
        else takeAppRequest(tabId, message.id, message.kind, message.input);
        return;
      case 'answered':
        openAppRequests.delete(message.id);
        dropAsked(tabId, message.id);
        store.receive(tabId, message);
        noteRecordChange(tabId);
        return;
      default:
        store.receive(tabId, message);
    }
  };

  const link: ChatLink = {
    handle,
    takeOpenAppRequests: () => {
      const open = [...openAppRequests].map(([id, request]) => ({ id, ...request }));
      openAppRequests.clear();
      return open;
    },
  };

  // Input written before a session opens is kept only up to 64 KiB (the daemon's
  // `MAX_EARLY_INPUT`), and the program and the plugin's files come to more: the bridge hears
  // them once open, the program first, which the loader on its command line runs.
  let isOpen = false;
  let hasGreeted = false;
  const greet = () => {
    if (!isOpen || hasGreeted || !isCurrent()) return;
    hasGreeted = true;
    const init = {
      type: 'init',
      token: randomHex(32),
      session: randomHex(16),
      files: PLUGIN_FILES,
      // The bridge says in `ready` whether the CLI already wrote this conversation.
      ...(claim ? { claim } : {}),
    };
    stream.write(`${JSON.stringify(BRIDGE_SOURCE)}\n`);
    stream.write(`${JSON.stringify(init)}\n`);
  };
  const stream = openBridgeStream(target.client, opening, {
    onOpen: () => {
      isOpen = true;
      greet();
    },
    onLine: (line, seq) => {
      if (isCurrent()) {
        // Taken in from here on, before what it sets off writes the record.
        seenSeqs.set(tabId, seq);
        noteRecordChange(tabId);
      }
      const message = line === null ? null : parseBridgeLine(line);
      if (!message) return;
      if (rejoin) rejoin.onLine(message, seq, link);
      else handle(message, 'live');
    },
    onReplay: (from) => rejoin?.onReplay(from, link),
    onLive: () => {
      rejoin?.onLive(link);
      // Still to start `claude`, it waits for the bridge's word as a new tab does.
      if (!isReady && startsClaude && isCurrent()) {
        timer = window.setTimeout(() => stop('bridge_failed'), READY_TIMEOUT_MS);
      }
    },
    onEnd: () => {
      if (isCurrent()) stop(isReady ? 'bridge_ended' : 'bridge_failed');
      // Kept for a removal and gone before it answered: nothing more will come.
      else port.close();
    },
    onTakenOver: (reason) => {
      if (!isCurrent()) return;
      // Another window watches it now, or nobody until the connection is back; this one lets go
      // without ending anything, and the chat stays as it is until it is watched again.
      logChatTab(tabId, 'a chat tab let go of its held bridge', { reason });
      bridges.delete(tabId);
      window.clearTimeout(timer);
      abandonAnswers(tabId);
    },
  });
  if (opening.kind === 'start') {
    timer = window.setTimeout(() => stop('bridge_failed'), READY_TIMEOUT_MS);
  }
  bridges.set(tabId, { stream, args, port });
  greet();
  return args;
}

/**
 * What the view asks a session once its plugin is up: usage, commands, models, modes, the list
 * of past sessions and the title. A rejoin asks it all again once its replay is over.
 */
export function askSessionState(tabId: string): void {
  send(tabId, { type: 'usage' });
  send(tabId, { type: 'list_commands' });
  send(tabId, { type: 'list_models' });
  send(tabId, { type: 'read_modes' });
  useHistoryStore.getState().update(tabId, (history) => ({ ...history, listState: 'loading' }));
  send(tabId, { type: 'list_sessions', requestId: beginHistoryRequest(tabId, 'list') });
  askSessionTitle(tabId);
}

/**
 * Asks the tab's bridge about the folder's repository. Resolves to null when the tab has no
 * bridge, the bridge could not run the command, or no answer came in time.
 */
export function askBridge<Q extends WorktreeQuestion>(
  tabId: string,
  question: Q,
  timeoutMs?: number,
): Promise<WorktreeAnswer<Q> | null> {
  const bridge = bridges.get(tabId);
  return bridge ? askWorktree(bridge.port, question, timeoutMs) : Promise.resolve(null);
}

function endHandover(tabId: string): void {
  const timer = handoverTimers.get(tabId);
  if (timer !== undefined) window.clearTimeout(timer);
  handoverTimers.delete(tabId);
}

/** Hands what waits over at the end of a turn. Imported late: the queue imports this module. */
function deliverNext(tabId: string): void {
  void import('./queue/waitingQueue').then((queue) => queue.deliverWaiting(tabId));
}

/**
 * A prompt went to the CLI: the tab is busy until its turn starts. One that starts none in time
 * counts as ended, and what waits behind it goes next.
 */
export function noteHandover(tabId: string): void {
  useChatStore.getState().setAwaitingTurn(tabId, true);
  endHandover(tabId);
  handoverTimers.set(
    tabId,
    window.setTimeout(() => {
      handoverTimers.delete(tabId);
      if (!useChatStore.getState().chats[tabId]?.awaitingTurn) return;
      useChatStore.getState().setAwaitingTurn(tabId, false);
      deliverNext(tabId);
    }, HANDOVER_TIMEOUT_MS),
  );
}

/** The store has taken the event in: a hand-over is over once its turn starts or cannot. */
function followTurn(tabId: string, event: ChatEvent): void {
  if (!useChatStore.getState().chats[tabId]?.awaitingTurn) endHandover(tabId);
  // Whatever way a turn ends, what waits goes next, as the CLI sends what was typed meanwhile.
  if (event.kind === 'turn_end') deliverNext(tabId);
  // Claude Code names a session after its first turns, and `/rename` names it at once.
  if (
    event.kind === 'turn_end' ||
    (event.kind === 'command_output' && (event.name === 'rename' || event.name === 'resume'))
  ) {
    askSessionTitle(tabId);
  }
}

/** Ends the bridge with the tab's session; the next session starts a new one. */
export function closeChatBridge(tabId: string): void {
  // A question about closing the tab was about the session that just ended.
  forgetCloseAsk(tabId);
  const bridge = bridges.get(tabId);
  if (!bridge) return;
  bridges.delete(tabId);
  abandonWorktreeRequests(bridge.port, true);
  // A removal under way is never cut short: the bridge closes once it has answered.
  const removal = removalsOn(bridge.port);
  if (removal) void removal.then(() => bridge.port.close());
  else bridge.port.close();
  abandonHistoryRequests(tabId);
  abandonAnswers(tabId);
  // Its `claude` is gone, and with it whatever waited in the terminal.
  useChatStore.getState().clearAttention(tabId);
}

/**
 * Takes the tab's bridge out of this module's hands without closing it, so a worktree can be
 * removed through it after the tab is gone. Whoever takes it closes it.
 */
export function detachBridge(tabId: string): BridgePort | null {
  const bridge = bridges.get(tabId);
  if (!bridge) return null;
  bridges.delete(tabId);
  abandonWorktreeRequests(bridge.port, true);
  abandonHistoryRequests(tabId);
  abandonAnswers(tabId);
  return bridge.port;
}

export function forgetChat(tabId: string): void {
  closeChatBridge(tabId);
  abandonAnswers(tabId);
  endHandover(tabId);
  folders.delete(tabId);
  launches.delete(tabId);
  seenSeqs.delete(tabId);
  takeHostEnded(tabId);
  forgetHistory(tabId);
  forgetTasksPanel(tabId);
  forgetOrgNotices(tabId);
  forgetWorktrees(tabId);
  forgetLaunch(tabId);
  forgetDraft(tabId);
  forgetSubSessions(tabId);
  forgetDaemonChat(tabId);
  // Releases the previews of what was still waiting.
  useChatStore.getState().remove(tabId);
}
