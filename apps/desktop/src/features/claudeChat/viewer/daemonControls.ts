// The menus' switches on a tab on the daemon's engine: mode, model, effort, Ultracode, fast mode,
// output style, a background task's stop, an MCP server's reconnect and the refreshes. The daemon
// drives the terminal for each; a switch counts as done once what the daemon sends shows it.
import type { DesktopRefresh } from '@/gen/proto';
import type { ChatMode, ChatState } from '../chatModel';
import { useChatStore } from '../chatStore';
import type { SwitchResult } from '../modeControl';
import { isModelOf } from '../modelSwitch';
import type { ModeSwitchResult } from '../sessionModes';
import type { StopResult } from '../tasks/taskStop';
import type { UltracodeResult } from '../ultracodeControl';
import { desktopCommand, sendDesktop, setEffort, setMode, setModel } from './daemonCommands';
import { daemonChatOf } from './daemonStore';
import { outcomeOf } from './toDesktopState';

/**
 * A switch waits this long for the daemon to show it; the CLI may hold it until it is idle. The
 * daemon itself gives up after 30 s (`ANSWER_WAIT_MS` of cm-chat): this has to be over before, or
 * a switch still on its way would look like one that was refused.
 */
const CONFIRM_MS = 28_000;
const STOP_MS = 10_000;
/** A relaunch and the one back to the mode before, which the daemon gives a minute each. */
const RELAUNCH_MS = 150_000;

type Settled =
  | { status: 'done' }
  | { status: 'unconfirmed' }
  | { status: 'failed'; reason: string | null };

/**
 * What became of the desktop command sent under `key`: what the CLI said of it, as the desktop's
 * frame tells (`outcomes`), or done once `isSo` shows it; unconfirmed at `timeoutMs`.
 */
async function settledBy(
  tabId: string,
  key: string,
  isSo: (chat: ChatState) => boolean,
  timeoutMs = CONFIRM_MS,
): Promise<Settled> {
  let said: Settled | null = null;
  const hasSaid = (chat: ChatState) => {
    const outcome = outcomeOf(daemonChatOf(tabId)?.viewer.desktop ?? null, key);
    if (outcome?.result === 'failed') said = { status: 'failed', reason: outcome.reason };
    else if (outcome?.result === 'unconfirmed') said = { status: 'unconfirmed' };
    else if (outcome?.result === 'done' || isSo(chat)) said = { status: 'done' };
    return said !== null;
  };
  return (await until(tabId, hasSaid, timeoutMs)) && said ? said : { status: 'unconfirmed' };
}

const switched = (settled: Settled): ModeSwitchResult =>
  settled.status === 'failed' ? { status: 'failed', refusal: settled.reason } : settled;

/** Resolves true once `isSo` holds for the tab's chat, false at `timeoutMs` or once it is gone. */
function until(
  tabId: string,
  isSo: (chat: ChatState) => boolean,
  timeoutMs = CONFIRM_MS,
): Promise<boolean> {
  const now = useChatStore.getState().chats[tabId];
  if (!now) return Promise.resolve(false);
  if (isSo(now)) return Promise.resolve(true);
  return new Promise((resolve) => {
    const finish = (isDone: boolean) => {
      clearTimeout(timer);
      stop();
      resolve(isDone);
    };
    const stop = useChatStore.subscribe((state) => {
      const chat = state.chats[tabId];
      if (!chat) finish(false);
      else if (isSo(chat)) finish(true);
    });
    const timer = setTimeout(() => finish(false), timeoutMs);
  });
}

const settled = (isDone: boolean): ModeSwitchResult =>
  isDone ? { status: 'done' } : { status: 'unconfirmed' };
const refused: ModeSwitchResult = { status: 'failed', refusal: null };

/** What each tab was last asked to switch to, until that switch is over. */
const asked = new Map<string, { target: ChatMode }>();

/** The mode a tab is on its way to: a key pressed again steps on from it, as in the CLI. */
export function modeAhead(tabId: string): ChatMode {
  const chat = useChatStore.getState().chats[tabId];
  return asked.get(tabId)?.target ?? chat?.switchingMode ?? chat?.mode ?? 'default';
}

const REFUSALS: Partial<Record<string, SwitchResult>> = {
  inTerminal: 'asking',
  working: 'busy',
  switching: 'switching',
};

/**
 * Switches the permission mode; into or out of full access the daemon starts `claude` again,
 * which may take a while and, failing, goes back to the mode before, and takes no other switch
 * meanwhile. A walk of the CLI's cycle goes on to a mode asked for after it, whose own call
 * then says how it went. Done once the switch is over and the mode is `target`.
 */
export async function switchMode(tabId: string, target: ChatMode): Promise<SwitchResult> {
  const chat = useChatStore.getState().chats[tabId];
  const ahead = asked.get(tabId)?.target ?? chat?.switchingMode;
  if (ahead && [chat?.mode, ahead, target].includes('bypass')) return 'switching';
  const mine = { target };
  asked.set(tabId, mine);
  const refusal = await setMode(tabId, target);
  if (refusal) {
    // Not back to an earlier call's target, which may be over: `switchingMode` names any left.
    if (asked.get(tabId) === mine) asked.delete(tabId);
    return REFUSALS[refusal.params?.reason ?? ''] ?? 'failed';
  }
  let isUnderway = false;
  const isOver = await until(
    tabId,
    (now) => {
      // A later request took the walk over: it says how it went.
      if (asked.get(tabId) !== mine) return true;
      if (now.switchingMode === target) isUnderway = true;
      return now.switchingMode === null && (now.mode === target || isUnderway);
    },
    RELAUNCH_MS,
  );
  if (asked.get(tabId) !== mine) return 'done';
  asked.delete(tabId);
  return isOver && useChatStore.getState().chats[tabId]?.mode === target ? 'done' : 'failed';
}

/**
 * Switches the model. Done once the one asked for is in force, or any other than before when the
 * switch is over: a word may stand for one no list names (`default`, `opusplan`). A switch that
 * is over and changed nothing was refused, as `/model` does an id it does not know.
 */
export async function switchModel(tabId: string, value: string): Promise<ModeSwitchResult> {
  const before = useChatStore.getState().chats[tabId];
  if (before?.switchingModel) return { status: 'busy' };
  if (!(await setModel(tabId, value))) return refused;
  let isUnderway = false;
  let isInForce = false;
  const isOver = await until(tabId, (chat) => {
    isInForce = chat.model !== null && isModelOf(chat.model, value, chat.modelChoices);
    if (chat.switchingModel !== null) isUnderway = true;
    return isInForce || (isUnderway && chat.switchingModel === null);
  });
  if (!isOver || isInForce) return settled(isOver);
  const now = useChatStore.getState().chats[tabId]?.model;
  return now && now !== before?.model ? { status: 'done' } : refused;
}

export async function switchEffort(tabId: string, level: string): Promise<ModeSwitchResult> {
  if (useChatStore.getState().chats[tabId]?.switchingEffort) return { status: 'busy' };
  if (!(await setEffort(tabId, level))) return refused;
  return settled(await until(tabId, (chat) => chat.effort === level));
}

export async function switchUltracode(tabId: string, isOn: boolean): Promise<UltracodeResult> {
  if (useChatStore.getState().chats[tabId]?.isSwitchingUltracode) return { status: 'busy' };
  const key = await sendDesktop(tabId, 'ultracode', { kind: 'setUltracode', isOn });
  if (key === null) return refused;
  return switched(await settledBy(tabId, key, (chat) => chat.isUltracode === isOn));
}

export async function switchFast(tabId: string, isOn: boolean): Promise<ModeSwitchResult> {
  if (useChatStore.getState().chats[tabId]?.modes.isSwitchingFast) return { status: 'busy' };
  const key = await sendDesktop(tabId, 'fast', { kind: 'setFast', isOn });
  if (key === null) return refused;
  return switched(await settledBy(tabId, key, (chat) => chat.modes.isFast === isOn));
}

export async function switchOutputStyle(tabId: string, name: string): Promise<ModeSwitchResult> {
  if (useChatStore.getState().chats[tabId]?.modes.isSwitchingStyle) return { status: 'busy' };
  const key = await sendDesktop(tabId, 'style', { kind: 'setOutputStyle', name });
  if (key === null) return refused;
  const wanted = name.toLowerCase();
  return switched(
    await settledBy(
      tabId,
      key,
      (chat) => (chat.modes.outputStyle ?? 'default').toLowerCase() === wanted,
    ),
  );
}

export async function stopTask(tabId: string, cliId: string): Promise<StopResult> {
  const key = await sendDesktop(tabId, 'task', { kind: 'stopTask', task: cliId });
  if (key === null) return { status: 'failed', reason: '' };
  const settled = await settledBy(
    tabId,
    key,
    (chat) => !chat.tasks.some((task) => task.cliId === cliId && task.state === 'running'),
    STOP_MS,
  );
  if (settled.status === 'failed') return { status: 'failed', reason: settled.reason ?? '' };
  return settled.status === 'done' ? settled : { status: 'unanswered' };
}

/** Sends the reconnect; how the server then stands comes with the desktop's next frame. */
export async function reconnectMcp(tabId: string, server: string): Promise<null> {
  await desktopCommand(tabId, 'mcp', { kind: 'reconnectMcp', server });
  return null;
}

export function refresh(tabId: string, what: DesktopRefresh): void {
  void desktopCommand(tabId, 'refresh', { kind: 'refresh', what });
}
