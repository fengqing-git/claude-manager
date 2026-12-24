// Where a message is that went as the connection to the daemon dropped: as far as this window
// shows it, and as the daemon says of the key it went under (`chat.sendState`).
import type { ChatSendState, ItemBody } from '@/gen/proto';
import { useChatStore } from '../chatStore';
import type { Went } from '../draft/draftStore';
import type { ChatViewer } from './chatViewer';
import { isDisconnected, linkOf, onCurrentChat } from './daemonLink';
import { daemonChatOf } from './daemonStore';
import { millis } from './decode';

/** The daemon has it: in its queue, or gone in. */
export type Found = 'queued' | 'sent';

/**
 * What became of it. `withdrawn`: taken out of the queue again, so that it went nowhere.
 * `missing`: the daemon never had it. `unknown`: the daemon cannot tell, and it shows nowhere.
 * `pending`: nobody can say yet.
 */
export type Fate = Found | 'withdrawn' | 'missing' | 'unknown' | 'pending';

export const isFound = (fate: Fate): fate is Found => fate === 'queued' || fate === 'sent';

/** How long a log knows the keys it took (`KEY_LIFETIME_SECONDS`). */
const KEY_LIFETIME_MS = 60 * 60 * 1000;

/** How far the sandbox's clock may be behind, which dates what is read from the record. */
const CLOCK_SLACK_MS = 5_000;
/** The record may date words anew: the same ones said this lately could pass for a later message. */
const LATELY_MS = 60_000;

/** Fewer characters than this are a message only as a whole, or as one of several sent as one. */
const SHORT_CHARS = 24;

/** The words alone: the CLI and the daemon space them anew, and put a picture's mark among them. */
function wordsOf(text: string): string {
  return text
    .replace(/\[Image #\d+\]/g, ' ')
    .split(/\s+/)
    .filter((word) => word !== '')
    .join(' ');
}

function isIn({ text, textTotal }: Extract<ItemBody, { kind: 'user' }>, sent: string): boolean {
  const words = wordsOf(sent);
  if (textTotal !== undefined) return text !== '' && words.startsWith(wordsOf(text));
  if (words.length >= SHORT_CHARS) return wordsOf(text).includes(words);
  return [text, ...text.split('\n\n')].some((part) => wordsOf(part) === words);
}

function isSaidSince({ entries }: ChatViewer, sent: string, since: number): boolean {
  return entries.some(({ item }) => {
    const { body } = item;
    return body.kind === 'user' && (millis(item.at) ?? 0) >= since && isIn(body, sent);
  });
}

/**
 * From when on the conversation may show the message that goes now: some seconds before, for a
 * slow clock, unless the same words show from about then already.
 */
export function sinceWhen(tabId: string, sent: string): number {
  const now = Date.now();
  const viewer = daemonChatOf(tabId)?.viewer;
  const isRepeated = viewer !== undefined && isSaidSince(viewer, sent, now - LATELY_MS);
  return isRepeated ? now : now - CLOCK_SLACK_MS;
}

/** Where this window shows the message: in the queue, or among what was said since it went. */
export function foundIn(tabId: string, { key, sent, at }: Went): Found | null {
  const viewer = daemonChatOf(tabId)?.viewer;
  if (!viewer) return null;
  if (viewer.queue.some((entry) => entry.key === key)) return 'queued';
  return isSaidSince(viewer, sent, at) ? 'sent' : null;
}

/** Only the log it went to can say that it never came, and only while it knows its keys. */
function neverCame({ state, epoch }: ChatSendState, went: Went): boolean {
  const isKnowing = epoch === went.epoch && Date.now() - went.at < KEY_LIFETIME_MS;
  return state === 'unknown' && isKnowing;
}

/** Asks the daemon what became of the message. */
export async function fateOf(tabId: string, went: Went): Promise<Fate> {
  const link = linkOf(tabId);
  if (!link) return 'unknown';
  let told: ChatSendState | null = null;
  try {
    const { key } = went;
    told = await onCurrentChat(link, (chat) => link.calls.sendState({ chat, key }));
  } catch (error) {
    // Any other refusal is an older daemon's, which does not know the question.
    if (isDisconnected(error)) return 'pending';
  }
  // The tab closed, or shows another conversation now.
  if (linkOf(tabId) !== link) return 'pending';
  if (told?.state === 'waiting') return 'queued';
  if (told?.state === 'taken') return 'sent';
  if (told?.state === 'withdrawn') return 'withdrawn';
  if (told && neverCame(told, went)) return 'missing';
  if (!link.isOpen) return 'pending';
  const found = foundIn(tabId, went);
  if (found) return found;
  // On its way into the terminal it shows nowhere yet.
  return useChatStore.getState().chats[tabId]?.awaitingTurn === true ? 'pending' : 'unknown';
}
