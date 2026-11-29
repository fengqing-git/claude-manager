import { readTerminalTail } from '@/features/terminal/terminalRegistry';
import { requestUltracode } from './bridgeSession';
import type { UltracodeReply } from './chatModel';
import { useChatStore } from './chatStore';
import * as daemon from './viewer/daemonChat';
import { isDaemonTab } from './viewer/engineSwitch';

// `/effort ultracode` is the only switch, and through the plugin its text comes back empty: the
// outcome is only drawn on the terminal. So a switch counts once the CLI's own words say so.

const TAIL_ROWS = 200;
const POLL_MS = 100;
/** The CLI answers only once idle, whatever it was busy with, so this is for an answer lost. */
const ANSWER_WAIT_MS = 120_000;
const SCREEN_WAIT_MS = 3_000;
const MAX_SENTENCE_CHARS = 300;
const NO_ANSWER = 'no_answer';

const MESSAGE = /Ultracode (?:on \(this session only\)|off\.|needs\s|isn['’]t available\s)/g;
const SENTENCE = /^.*?[.!?](?=\s|$)/;
/** Box drawing, `⎿` and `❯`: where the CLI's frame takes over from a sentence with no full stop. */
const FRAME = /[─-╿⎿❯]/;

export type UltracodeOutcome =
  | { kind: 'on' }
  | { kind: 'off' }
  | { kind: 'refused'; sentence: string };

export type UltracodeResult =
  | { status: 'done' }
  /** Another switch of this tab is under way; this one did nothing. */
  | { status: 'busy' }
  /** The CLI hasn't answered; the command is still queued and may yet take effect. */
  | { status: 'unconfirmed' }
  /** `refusal` is the CLI's sentence, when it gave one. */
  | { status: 'failed'; refusal: string | null };

function sentenceAt(text: string, start: number): string {
  const [drawn = ''] = text.slice(start, start + MAX_SENTENCE_CHARS).split(FRAME);
  return (SENTENCE.exec(drawn)?.[0] ?? drawn).trim();
}

function findOutcomes(screen: string): UltracodeOutcome[] {
  const text = screen.replace(/\s+/g, ' ');
  return Array.from(text.matchAll(MESSAGE), (match): UltracodeOutcome => {
    if (match[0].startsWith('Ultracode on')) return { kind: 'on' };
    if (match[0].startsWith('Ultracode off')) return { kind: 'off' };
    return { kind: 'refused', sentence: sentenceAt(text, match.index) };
  });
}

/** The last outcome in text the CLI drew, which the terminal may have wrapped anywhere. */
export function parseUltracodeOutcome(screen: string): UltracodeOutcome | null {
  return findOutcomes(screen).at(-1) ?? null;
}

function isSame(first: UltracodeOutcome | undefined, second: UltracodeOutcome | undefined) {
  return first?.kind === 'refused' && second?.kind === 'refused'
    ? first.sentence === second.sentence
    : first?.kind === second?.kind;
}

/** Repeating a switch draws the same words again, so an equal last line needs a higher count. */
function newOutcome(
  before: readonly UltracodeOutcome[],
  now: readonly UltracodeOutcome[],
): UltracodeOutcome | null {
  const last = now.at(-1);
  if (!last) return null;
  return now.length > before.length || !isSame(last, before.at(-1)) ? last : null;
}

const sleep = (milliseconds: number) =>
  new Promise((resolve) => window.setTimeout(resolve, milliseconds));

const readOutcomes = (tabId: string) => findOutcomes(readTerminalTail(tabId, TAIL_ROWS));

const activeChat = (tabId: string) => {
  const chat = useChatStore.getState().chats[tabId];
  return chat?.phase === 'active' ? chat : null;
};

/** The CLI's words; null when it finished without any, or the session ended. */
async function waitForOutcome(
  tabId: string,
  isOn: boolean,
  before: readonly UltracodeOutcome[],
  lastSerial: number,
): Promise<UltracodeOutcome | typeof NO_ANSWER | null> {
  let deadline = Date.now() + ANSWER_WAIT_MS;
  let hasReply = false;
  for (let chat = activeChat(tabId); chat; chat = activeChat(tabId)) {
    const reply = chat.ultracodeReply;
    if (reply && reply.serial > lastSerial && reply.isOn === isOn) {
      const said = parseUltracodeOutcome(reply.text);
      if (said) return said;
      if (!hasReply) deadline = Date.now() + SCREEN_WAIT_MS;
      hasReply = true;
    }
    const outcome = newOutcome(before, readOutcomes(tabId));
    if (outcome?.kind === 'refused' || outcome?.kind === (isOn ? 'on' : 'off')) return outcome;
    // The CLI holds the command back until the session is idle.
    if (chat.isRunning) deadline = Date.now() + (hasReply ? SCREEN_WAIT_MS : ANSWER_WAIT_MS);
    if (Date.now() >= deadline) return hasReply ? outcome : NO_ANSWER;
    await sleep(POLL_MS);
  }
  return null;
}

/**
 * Takes up what the CLI did with no switch waiting: an answer that came after one gave up, or
 * `/effort ultracode` typed in the terminal. The last word on screen is where the CLI stands, so
 * even one already there is right; a refusal changes nothing.
 */
export async function followUltracode(tabId: string, reply: UltracodeReply): Promise<void> {
  // The daemon reads the terminal itself and says where Ultracode stands.
  if (isDaemonTab(tabId)) return;
  const store = useChatStore.getState();
  const said = parseUltracodeOutcome(reply.text);
  if (said) {
    if (said.kind !== 'refused') store.setUltracode(tabId, said.kind === 'on');
    return;
  }
  const deadline = Date.now() + SCREEN_WAIT_MS;
  while (activeChat(tabId)) {
    const last = parseUltracodeOutcome(readTerminalTail(tabId, TAIL_ROWS));
    if (last && last.kind !== 'refused') {
      const isOn = last.kind === 'on';
      if (reply.isOn === null || reply.isOn === isOn) store.setUltracode(tabId, isOn);
      if (reply.isOn === isOn) return;
    }
    if (Date.now() >= deadline) return;
    await sleep(POLL_MS);
  }
}

/** Switches Ultracode for this tab's session and says only what the CLI confirmed. */
export async function switchUltracode(tabId: string, isOn: boolean): Promise<UltracodeResult> {
  const store = useChatStore.getState();
  const chat = activeChat(tabId);
  if (!chat) return { status: 'failed', refusal: null };
  if (isDaemonTab(tabId)) return daemon.switchUltracode(tabId, isOn);
  if (chat.isSwitchingUltracode) return { status: 'busy' };
  store.setUltracodeSwitching(tabId, true);
  try {
    const before = readOutcomes(tabId);
    store.askUltracode(tabId);
    requestUltracode(tabId, isOn);
    const outcome = await waitForOutcome(tabId, isOn, before, chat.ultracodeReply?.serial ?? 0);
    if (outcome === NO_ANSWER) return { status: 'unconfirmed' };
    if (!outcome) return { status: 'failed', refusal: null };
    if (outcome.kind === 'refused') return { status: 'failed', refusal: outcome.sentence };
    store.setUltracode(tabId, outcome.kind === 'on');
    return outcome.kind === (isOn ? 'on' : 'off')
      ? { status: 'done' }
      : { status: 'failed', refusal: null };
  } finally {
    store.setUltracodeSwitching(tabId, false);
  }
}
