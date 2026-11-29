// Fast mode and the output style: the plugin runs the CLI's `/fast` and `/output-style`, which the
// CLI queues until the session is idle. A switch counts only once the CLI's own word confirms it,
// as `ultracodeControl` does for Ultracode.
import { readTerminalTail } from '@/features/terminal/terminalRegistry';
import { requestAnswer } from './bridgeSession';
import { fastWordIn, fastWords, type SessionModes } from './chatModel';
import { useChatStore } from './chatStore';
import { showAnyDialog, watchDialogs } from './terminalConfirm';
import * as daemon from './viewer/daemonChat';
import { isDaemonTab } from './viewer/engineSwitch';

export { NO_MODES, type SessionModes } from './chatModel';

export type ModeSwitchResult =
  /** `isReread`: the next request reads the whole conversation again, slower and dearer. */
  | { status: 'done'; isReread?: true }
  /** Another switch of the same kind is under way in this tab; this one did nothing. */
  | { status: 'busy' }
  /** The CLI has not answered; the command may still run once the session is idle. */
  | { status: 'unconfirmed' }
  /** `refusal`: the CLI's first sentence, when it gave one. */
  | { status: 'failed'; refusal: string | null };

const ANSWER_WAIT_MS = 120_000;
const SCREEN_WAIT_MS = 3_000;
const POLL_MS = 100;
const TAIL_ROWS = 200;
const MAX_SENTENCE_CHARS = 300;

const SENTENCE = /^.*?[.!?](?=\s|$)/s;
/** A line where the CLI turned `/fast` down: "Fast mode unavailable: …", "Fast mode requires …". */
const FAST_REFUSAL = /\bFast mode (?!ON\b|OFF\b)\S[^\n]*/g;

/** Fast mode runs on Opus and Fable only. */
export function supportsFast(model: string | null): boolean {
  return model !== null && /opus|fable/i.test(model);
}

/** The CLI's default style: none named, or `default` in any case. */
export function isDefaultStyle(name: string | null): boolean {
  return name === null || name.trim().toLowerCase() === 'default';
}

function firstSentence(text: string): string | null {
  const trimmed = text.trim().slice(0, MAX_SENTENCE_CHARS);
  if (trimmed === '') return null;
  return (SENTENCE.exec(trimmed)?.[0] ?? trimmed).trim();
}

const sleep = (milliseconds: number) =>
  new Promise((resolve) => window.setTimeout(resolve, milliseconds));

const activeChat = (tabId: string) => {
  const chat = useChatStore.getState().chats[tabId];
  return chat?.phase === 'active' ? chat : null;
};

const patchModes = (tabId: string, patch: Partial<SessionModes>) =>
  useChatStore.getState().patchModes(tabId, patch);

interface FastScreen {
  words: readonly boolean[];
  refusals: readonly string[];
}

function fastOnScreen(tabId: string): FastScreen {
  const screen = readTerminalTail(tabId, TAIL_ROWS);
  const refusals = Array.from(screen.matchAll(FAST_REFUSAL), (match) => match[0].trim());
  return { words: fastWords(screen), refusals };
}

const isNewer = <T>(now: readonly T[], before: readonly T[]) =>
  now.length > 0 && (now.length > before.length || now.at(-1) !== before.at(-1));

/**
 * What the terminal drew of `/fast` since `before` was read, within 3 s: a "Fast mode ON|OFF", or
 * the line that turned it down. The same words again need a higher count, and old ones may have
 * scrolled away.
 */
async function fastDrawn(
  tabId: string,
  before: FastScreen,
): Promise<{ isOn: boolean } | { refusal: string } | null> {
  const deadline = Date.now() + SCREEN_WAIT_MS;
  while (activeChat(tabId)) {
    const now = fastOnScreen(tabId);
    const word = now.words.at(-1);
    if (word !== undefined && isNewer(now.words, before.words)) return { isOn: word };
    const refusal = now.refusals.at(-1);
    if (refusal !== undefined && isNewer(now.refusals, before.refusals)) {
      return { refusal: firstSentence(refusal) ?? refusal };
    }
    if (Date.now() >= deadline) return null;
    await sleep(POLL_MS);
  }
  return null;
}

function fastOutcome(isOn: boolean, said: boolean): ModeSwitchResult {
  return said === isOn ? { status: 'done' } : { status: 'failed', refusal: null };
}

async function runFast(tabId: string, isOn: boolean): Promise<ModeSwitchResult> {
  const before = fastOnScreen(tabId);
  const answering = requestAnswer(tabId, { type: 'set_fast', isOn }, ANSWER_WAIT_MS);
  // Turning fast mode on can switch the model, which the CLI may ask about first: the person
  // answers whatever it asks, in the terminal.
  const dialogs = watchDialogs(tabId, showAnyDialog);
  const answer = await answering.finally(() => dialogs.stop());
  if (answer) {
    const said = fastWordIn(answer.text);
    if (said !== null) {
      patchModes(tabId, { isFast: said });
      return fastOutcome(isOn, said);
    }
    const refusal = firstSentence(answer.text);
    if (refusal !== null) return { status: 'failed', refusal };
    if (answer.setting === isOn) {
      patchModes(tabId, { isFast: isOn });
      return { status: 'done' };
    }
  }
  const drawn = await fastDrawn(tabId, before);
  if (drawn === null) return { status: 'unconfirmed' };
  if ('refusal' in drawn) return { status: 'failed', refusal: drawn.refusal };
  patchModes(tabId, { isFast: drawn.isOn });
  return fastOutcome(isOn, drawn.isOn);
}

/** Turns fast mode on or off for this tab's session and says only what the CLI confirmed. */
export async function switchFast(tabId: string, isOn: boolean): Promise<ModeSwitchResult> {
  const chat = activeChat(tabId);
  if (!chat) return { status: 'failed', refusal: null };
  if (isDaemonTab(tabId)) return daemon.switchFast(tabId, isOn);
  if (chat.modes.isSwitchingFast) return { status: 'busy' };
  patchModes(tabId, { isSwitchingFast: true });
  try {
    return await runFast(tabId, isOn);
  } finally {
    patchModes(tabId, { isSwitchingFast: false });
  }
}

const styleKey = (name: string | null) => (isDefaultStyle(name) ? null : name?.toLowerCase());

/** Switches the folder's output style, from the next message on, as the CLI confirms it. */
export async function switchOutputStyle(tabId: string, name: string): Promise<ModeSwitchResult> {
  const chat = activeChat(tabId);
  if (!chat) return { status: 'failed', refusal: null };
  if (isDaemonTab(tabId)) return daemon.switchOutputStyle(tabId, name);
  if (chat.modes.isSwitchingStyle) return { status: 'busy' };
  patchModes(tabId, { isSwitchingStyle: true });
  try {
    const answer = await requestAnswer(tabId, { type: 'set_output_style', name }, ANSWER_WAIT_MS);
    if (!answer) return { status: 'unconfirmed' };
    if (styleKey(answer.current) !== styleKey(name)) {
      return { status: 'failed', refusal: firstSentence(answer.text) };
    }
    patchModes(tabId, { outputStyle: isDefaultStyle(answer.current) ? null : answer.current });
    return { status: 'done' };
  } finally {
    patchModes(tabId, { isSwitchingStyle: false });
  }
}
