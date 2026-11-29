// Starting a chat tab on the daemon's engine (`chat.start` with the tab's host), and taking one up
// again after a reload or a relaunch from what its host says. The daemon opens the bridge and
// starts `claude`; the tab watches the conversation and shows the host's terminal once it runs.
import { holdChatHost } from '@/features/terminal/chatHosts';
import { terminalSizeOf } from '@/features/terminal/terminalRegistry';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { chatCalls } from '@/ipc/chat';
import type { DaemonClient } from '@/ipc/client';
import { toApiError } from '@/ipc/errors';
import type { ApiError, ChatHost, ChatRef, StartChat } from '@/ipc/types';
import { folders } from '../bridgeRegistry';
import { launchEffort, launchModel } from '../bridgeSession';
import type { ChatMode } from '../chatModel';
import { useChatStore } from '../chatStore';
import { takeHostEnded } from '../hosting/hostEnded';
import { putBackInBox } from '../hosting/putBack';
import { currentSeam } from '../hosting/seamState';
import { readFolderPrefs } from '../prefs/folderPrefs';
import { logChatTab } from '../sessionLog';
import { conversationOf } from '../subSession/subSessionIds';
import { followSubSessions } from '../subSession/subSessionLinks';
import { takeLaunchChoice } from '../worktree/worktreeLaunch';
import type { WorktreeLaunch } from '../worktree/worktreeModel';
import { nameProblem } from '../worktree/worktreeName';
import { beginWorktrees } from '../worktree/worktreeSession';
import { handOverWaiting } from './daemonHandover';
import { actionKey, linkOf, putLink } from './daemonLink';
import { readDaemonRecord } from './daemonRecord';
import { createDaemonChat } from './daemonState';
import { putDaemonChat } from './daemonStore';
import { watchChat } from './daemonWatch';
import { forgetEngineFailure } from './engineFailure';
import {
  type EngineSwitch,
  noteEngine,
  readEngineSwitch,
  startsOnAppInstead,
} from './engineSwitch';
import { INITIAL_VIEW } from './viewState';

export type StartClient = Pick<
  DaemonClient,
  'call' | 'watchChat' | 'onConnectionChange' | 'connectionState'
>;

export interface DaemonLaunch {
  resume?: string;
  fork?: boolean;
  worktree?: WorktreeLaunch;
}

/**
 * Whether the contract can start the tab as the app's engine would: full access needs a
 * confirmation `chat.start` has no word for, and a worktree only goes by its name.
 */
export function isStartable(mode: ChatMode | undefined, launch: DaemonLaunch): boolean {
  if (mode === 'bypass') return false;
  const worktree = launch.resume ? undefined : launch.worktree;
  if (!worktree) return true;
  return (
    worktree.name !== null &&
    worktree.name !== '' &&
    nameProblem(worktree.name) === null &&
    !worktree.setsBase
  );
}

interface Begun {
  client: StartClient;
  instance: string;
  cwd: string;
  host: ChatHost;
  chat: ChatRef;
  capabilities: readonly string[];
  /** A fork's start: `chat` is its stand-in until its plugin names it. */
  isFork?: boolean;
}

/** The tab now shows `chat`: its viewer starts, and its watch opens. */
function begin(tabId: string, begun: Begun): void {
  const { client, instance, cwd, host, chat } = begun;
  const store = useChatStore.getState();
  // What waited on the app's own engine goes to the daemon's queue instead of back to the box.
  const held = store.viewers[tabId] ? [] : (store.chats[tabId]?.waiting ?? []);
  noteEngine(tabId, 'daemon');
  forgetEngineFailure(tabId);
  folders.set(tabId, { instance, cwd });
  followSubSessions();
  beginWorktrees(tabId, cwd);
  putLink({
    tabId,
    calls: chatCalls(client as DaemonClient),
    client,
    instance,
    host: host.id,
    capabilities: begun.capabilities,
    chat,
    standIn: begun.isFork ? chat : null,
  });
  putDaemonChat(tabId, createDaemonChat(chat, INITIAL_VIEW));
  // It carries on a conversation that stopped while the app was away: the conversation says why.
  const endedBy = takeHostEnded(tabId);
  if (endedBy) store.notify(tabId, 'host_ended', endedBy, Date.now());
  holdChatHost(tabId, { ...host, engine: 'daemon', chat }, client);
  watchChat(tabId);
  const seam = currentSeam();
  const { waiting } = readDaemonRecord(seam?.recordOf(tabId));
  void handOverWaiting(tabId, seam ? { client, host: host.id, waiting } : null, held, (left) =>
    putBackInBox(tabId, left),
  );
}

/**
 * How a start on the daemon's engine went: true once the tab is the daemon's (or gone), false
 * when the app's own engine is to start it, and `inUse` when a `claude` runs the conversation
 * already, the daemon's or the app's: nothing may start a second one.
 */
export type DaemonStarted = boolean | { inUse: ApiError };

/**
 * Starts the tab's conversation on the daemon's engine in `host`, a host none of whose programs
 * started yet. False when the daemon would not: the tab then starts on the app's own engine, as
 * nothing was started for it.
 */
export async function startDaemonTab(
  tabId: string,
  client: StartClient,
  host: ChatHost,
  launch: DaemonLaunch,
  engine: EngineSwitch,
): Promise<DaemonStarted> {
  const tab = useTerminalStore.getState().tabs[tabId];
  if (!tab) return true;
  const { instance, cwd } = host;
  const mode = tab.mode ?? readFolderPrefs(instance, cwd).mode ?? undefined;
  if (!isStartable(mode, launch)) return false;
  const model = launchModel(tabId);
  const effort = launchEffort(tabId, instance, cwd, launch.resume);
  const size = terminalSizeOf(tabId);
  const parent = tab.parent ? conversationOf(tab.parent) : null;
  const worktree = launch.resume ? undefined : (launch.worktree?.name ?? undefined);
  const params: StartChat = {
    instance,
    folder: cwd,
    key: actionKey('start'),
    host: host.id,
    ...(mode ? { mode } : {}),
    ...(model ? { model } : {}),
    effort,
    ...(worktree ? { worktree } : {}),
    ...(launch.resume ? { resume: { session: launch.resume, isFork: launch.fork === true } } : {}),
    ...(size ? { size } : {}),
    ...(parent ? { parent } : {}),
  };
  let chat: ChatRef;
  try {
    ({ chat } = await chatCalls(client as DaemonClient).start(params));
  } catch (error) {
    const refusal = toApiError(error);
    if (refusal.code === 'conversation_in_use') {
      logChatTab(tabId, 'a chat tab found its conversation running', {
        place: refusal.params?.place ?? 'unknown',
      });
      return { inUse: refusal };
    }
    logChatTab(tabId, 'the daemon engine would not start a chat tab', {
      why: startsOnAppInstead(error),
    });
    return false;
  }
  if (!useTerminalStore.getState().tabs[tabId]) return true;
  // What the tab it moved from chose went on its way with the start.
  takeLaunchChoice(tabId);
  logChatTab(tabId, 'a chat tab started on the daemon engine');
  begin(tabId, {
    client,
    instance,
    cwd,
    host,
    chat,
    capabilities: engine.capabilities,
    isFork: launch.fork === true && launch.resume !== undefined,
  });
  return true;
}

/**
 * A tab on the daemon's engine put back, or found again after the connection dropped: it watches
 * its conversation again, the latest the host names. It stays on that engine whatever the switch
 * says now; a daemon that no longer runs conversations leaves it to its terminal.
 */
export async function watchDaemonHost(
  tabId: string,
  client: StartClient,
  host: ChatHost,
): Promise<void> {
  const chat = host.chat;
  if (!chat) return;
  const link = linkOf(tabId);
  if (link && link.chat.session === chat.session) {
    if (link.watch === null) watchChat(tabId);
    return;
  }
  noteEngine(tabId, 'daemon');
  const engine = await readEngineSwitch(chatCalls(client as DaemonClient));
  if (!useTerminalStore.getState().tabs[tabId] || linkOf(tabId)) return;
  const begun = { client, instance: host.instance, cwd: host.cwd, host, chat };
  begin(tabId, { ...begun, capabilities: engine.capabilities });
}
