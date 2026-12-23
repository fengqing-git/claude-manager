// A message the connection to the daemon dropped under: whether the daemon has it is known only once
// it is back. The words are in the box again meanwhile (`ComposerDraft.unsure`). Sent again as they
// are, they go under the key they went with, which the daemon does once; found in the conversation
// or in its queue, they leave the box by themselves.
import type { ItemBody } from '@/gen/proto';
import { i18n } from '@/i18n';
import { showToast } from '@/ui/Toast';
import { useChatStore } from '../chatStore';
import {
  type ComposerDraft,
  dropUnsure,
  readDraft,
  restoreDraft,
  type UnsureSend,
} from '../draft/draftStore';
import { settleUnsureNotices } from './daemonState';
import { changeDaemonChat, daemonChatOf } from './daemonStore';
import { millis } from './decode';

/** How a message went: under which key, in which words, when. */
export type Went = Pick<UnsureSend, 'key' | 'sent' | 'at'>;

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

/** Whether the daemon has the message: it waits in the queue, or was said since it went. */
export function isSaid(tabId: string, { key, sent, at }: Went): boolean {
  const viewer = daemonChatOf(tabId)?.viewer;
  if (!viewer) return false;
  if (viewer.queue.some((entry) => entry.key === key)) return true;
  return viewer.entries.some(({ item }) => {
    const { body } = item;
    return body.kind === 'user' && (millis(item.at) ?? 0) >= at && isIn(body, sent);
  });
}

/** Puts the message back in the box, which knows from now on that it may have gone. */
export function keepUnsure(tabId: string, draft: ComposerDraft, { key, sent, at }: Went): void {
  const idsOf = (held: readonly { id: string }[]) => held.map(({ id }) => id);
  const { text, images, files } = draft;
  const own = { text, images: idsOf(images), files: idsOf(files) };
  restoreDraft(tabId, { ...draft, unsure: { key, sent, at, ...own } });
}

/**
 * Looks for the message in the box that may have gone, after each word of the daemon's. `isBack`:
 * the conversation was just opened again, so one that is not there did not go.
 */
export function settleUnsure(tabId: string, isBack: boolean): void {
  const { unsure } = readDraft(tabId);
  if (unsure && isSaid(tabId, unsure)) {
    dropUnsure(tabId);
    changeDaemonChat(tabId, (state) => settleUnsureNotices(state, null));
    showToast({ title: i18n.t('chat.notSent.arrived'), leavesBoxFree: true });
    return;
  }
  // On its way into the terminal it shows nowhere yet, and a command may never.
  const isGoingIn = useChatStore.getState().chats[tabId]?.awaitingTurn === true;
  if (!isBack || isGoingIn || unsure?.sent.startsWith('/')) return;
  changeDaemonChat(tabId, (state) => settleUnsureNotices(state, unsure ? 'disconnected' : null));
}
