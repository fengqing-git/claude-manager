// Where a chat tab's conversation starts (`stage2.md`, 遷移與回退): decided once, as it starts, by
// `chat.hello`'s engine switch. A host none of whose programs started yet may start it on the
// daemon's engine; a host that already runs one engine's programs goes on with them, so a tab
// never changes engine on the way. Anything the daemon will not start starts as in stage 1,
// but a conversation the daemon's runner already runs is joined there, on either switch
// (`viewer/daemonJoin.ts`): one conversation never gets a second `claude`.
import { chatHostOf, isRoleRunning, releaseChatHost } from '@/features/terminal/chatHosts';
import { prepareChatHost } from '@/features/terminal/hostStart';
import {
  connectTerminal,
  reconnectTerminal,
  type SessionTarget,
  type TerminalProgram,
} from '@/features/terminal/terminalRegistry';
import { type TerminalTab, useTerminalStore } from '@/features/terminal/terminalStore';
import { chatCalls } from '@/ipc/chat';
import type { ChatHost } from '@/ipc/types';
import { closeChatBridge, startChatBridge } from './bridgeSession';
import { reopenChat } from './reopenChat';
import { joinRunningHost, runningHostOf } from './viewer/daemonJoin';
import { leaveDaemonEngine } from './viewer/daemonLeave';
import { type DaemonLaunch, startDaemonTab, watchDaemonHost } from './viewer/daemonStart';
import { isDaemonTab, readEngineSwitch } from './viewer/engineSwitch';
import type { WorktreeLaunch } from './worktree/worktreeModel';

/** What a chat tab takes up, read as it starts: filled in later, they must not start it over. */
export interface ChatTabLaunch {
  resume?: string;
  fork?: boolean;
  newSession?: string;
  worktree?: WorktreeLaunch;
}

type StartedTab = Pick<TerminalTab, 'id' | 'kind' | 'cwd' | 'mode'>;

/** No program of either engine ever started in it: its engine is still to choose. */
function isFresh(host: ChatHost): boolean {
  return (
    host.state.kind === 'live' &&
    host.engine === 'app' &&
    host.terminal === null &&
    host.bridge === null
  );
}

function isDaemonHost(
  host: ChatHost | null,
): host is ChatHost & { chat: NonNullable<ChatHost['chat']> } {
  return host?.engine === 'daemon' && host.chat !== null && host.state.kind === 'live';
}

/**
 * Starts it on the daemon's engine when the switch says so and the daemon takes it. A
 * conversation a `claude` already runs never falls back to the app's engine: the tab joins the
 * daemon's runner, or says that another tab runs it.
 */
async function onDaemon(
  tabId: string,
  target: SessionTarget,
  host: ChatHost | null,
  launch: DaemonLaunch,
): Promise<boolean> {
  if (isDaemonHost(host)) {
    await watchDaemonHost(tabId, target.client, host);
    return true;
  }
  if (!host || !isFresh(host)) return false;
  const engine = await readEngineSwitch(chatCalls(target.client));
  if (!engine.isOn) return false;
  const started = await startDaemonTab(tabId, target.client, host, launch, engine);
  if (typeof started === 'boolean') return started;
  if (!(await joinIfRunning(tabId, target, launch))) {
    useTerminalStore.getState().updateTab(tabId, { phase: 'failed', error: started.inUse });
  }
  return true;
}

/**
 * A tab that takes up a conversation the daemon's runner runs now watches it there instead of
 * starting it: true once it does (or another tab here shows it). A host the tab made for it
 * and never started anything in ends.
 */
async function joinIfRunning(
  tabId: string,
  target: SessionTarget,
  launch: DaemonLaunch,
): Promise<boolean> {
  if (!launch.resume || launch.fork) return false;
  const held = chatHostOf(tabId);
  if (held && !isFresh(held)) return false;
  const running = await runningHostOf(target.client, launch.resume, target.instance);
  if (!running || running.id === held?.id || !useTerminalStore.getState().tabs[tabId]) {
    return false;
  }
  if (held) {
    releaseChatHost(tabId);
    void target.client.call('chatHost.end', { host: held.id }).catch(() => {});
  }
  await joinRunningHost(tabId, target.client, running);
  return true;
}

const starting = new Map<string, Promise<void>>();

/**
 * Starts a chat tab: its host first, so the background service holds both programs; then its
 * conversation on the engine the switch picks. On the app's engine the bridge comes first, and
 * `claude` with its plugin, or plain if there is none; a tab put back whose bridge still runs
 * takes that bridge's word for `claude`'s arguments.
 */
export function startTab(tab: StartedTab, target: SessionTarget, launch: ChatTabLaunch) {
  const running = starting.get(tab.id);
  if (running) return running;
  const started = start(tab, target, launch).finally(() => starting.delete(tab.id));
  starting.set(tab.id, started);
  return started;
}

async function start(tab: StartedTab, target: SessionTarget, launch: ChatTabLaunch) {
  const isJoined = await joinIfRunning(tab.id, target, launch);
  const host = isJoined ? null : await prepareChatHost(tab.id, target);
  if (isJoined || (await onDaemon(tab.id, target, host, launch))) {
    // A tab the daemon would not start for a reason of its own says so, and starts nothing.
    if (isDaemonTab(tab.id)) connectTerminal(tab.id, target, { kind: tab.kind, cwd: tab.cwd });
    return;
  }
  leaveDaemonEngine(tab.id);
  const args = await startChatBridge(
    tab.id,
    target,
    tab.cwd,
    launch.resume,
    tab.mode,
    launch.worktree,
    launch.fork,
    launch.newSession,
  );
  connectTerminal(tab.id, target, { kind: tab.kind, cwd: tab.cwd, args });
}

type ReopenedTab = Pick<
  TerminalTab,
  'id' | 'kind' | 'cwd' | 'resume' | 'fork' | 'mode' | 'worktree' | 'newSession'
>;

/**
 * An ended or failed chat tab starts again in its host, taking its conversation up where it was:
 * on the engine the switch picks now (`stage2.md`: a restart decides again).
 */
export async function restartTab(
  tab: ReopenedTab,
  target: SessionTarget,
  program: Extract<TerminalProgram, { kind: 'claude' | 'shell' }>,
): Promise<void> {
  const launch = { resume: tab.resume, fork: tab.fork, worktree: tab.worktree };
  const isJoined = await joinIfRunning(tab.id, target, launch);
  const host = isJoined ? null : await prepareChatHost(tab.id, target);
  if (isJoined || (await onDaemon(tab.id, target, host, launch))) {
    if (isDaemonTab(tab.id)) reconnectTerminal(tab.id, target, program);
    return;
  }
  leaveDaemonEngine(tab.id);
  const args = await reopenChat(tab, target);
  reconnectTerminal(tab.id, target, { ...program, args });
}

/**
 * The daemon's engine failed this tab: its conversation ends there and starts again on the app's
 * own engine, in a host of its own, taking the session up (`--resume`).
 */
export async function reopenOnAppEngine(tabId: string, target: SessionTarget): Promise<void> {
  const tab = useTerminalStore.getState().tabs[tabId];
  if (!tab) return;
  const session = useTerminalStore.getState().tabs[tabId]?.resume;
  const held = releaseChatHost(tabId);
  leaveDaemonEngine(tabId);
  // Whatever bridge the tab still had is no use to the conversation that starts now.
  closeChatBridge(tabId);
  if (held) {
    await held.client.call('chatHost.end', { host: held.host.id }).catch(() => {});
  }
  await prepareChatHost(tabId, target);
  const now = useTerminalStore.getState().tabs[tabId];
  if (!now) return;
  const args = await reopenChat({ ...now, ...(session ? { resume: session } : {}) }, target);
  reconnectTerminal(tabId, target, {
    kind: now.kind === 'shell' ? 'shell' : 'claude',
    cwd: now.cwd,
    args,
  });
}

/** Whether the tab's own `claude` still runs in its host for the daemon's engine. */
export function isDaemonRunning(tabId: string): boolean {
  const host = chatHostOf(tabId);
  return isDaemonHost(host) && isRoleRunning(host.terminal);
}
