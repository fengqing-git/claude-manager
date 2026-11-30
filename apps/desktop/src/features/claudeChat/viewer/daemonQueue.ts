// The box and the waiting list of a tab on the daemon's engine: a message goes as one `send`
// (the daemon types it into the terminal, or queues it while Claude works), and the list is the
// daemon's queue, which an entry leaves by `unqueue`, back to the box or not. An entry taken back
// leaves the list at once and comes back if the daemon would not let it go.
import type { ChatImage } from '@/gen/proto';
import { useChatStore } from '../chatStore';
import { MAX_IMAGES, type PendingImage } from '../composerFiles';
import type { SendOutcome } from '../composerSend';
import {
  addDraftImages,
  readDraft,
  restoreDraft,
  setDraftText,
  takeDraft,
} from '../draft/draftStore';
import { noteRecordChange } from '../hosting/recordSignals';
import { slashRoute } from '../slashRoutes';
import { openTerminalElsewhere } from '../terminalOpeners';
import { stop, tryCommand } from './daemonCommands';
import { addImage, pendingImageOf } from './daemonContent';
import { unwithdraw, withdraw } from './daemonState';
import { changeDaemonChat } from './daemonStore';

const store = () => useChatStore.getState();

/** What became of a message handed to the daemon. */
export type Handed = 'sent' | 'queued' | 'kept' | 'full';

/**
 * Hands one message to the daemon: its pictures first, then the `send`. `now` stops a running
 * turn and sends it next. Anything refused says why in the conversation and leaves it unsent.
 */
export async function handMessage(
  tabId: string,
  text: string,
  images: readonly PendingImage[],
  { isNow = false, isRelayed = false }: { isNow?: boolean; isRelayed?: boolean } = {},
): Promise<Handed> {
  const ids: string[] = [];
  for (const image of images) {
    const id = await addImage(tabId, image);
    if (id === null) {
      store().notify(tabId, 'image_failed', '');
      return 'kept';
    }
    ids.push(id);
  }
  const when = isNow ? 'now' : 'queue';
  const outcome = await tryCommand(tabId, 'send', { kind: 'send', text, images: ids, when });
  if ('result' in outcome) return outcome.result.outcome === 'queued' ? 'queued' : 'sent';
  const { error } = outcome;
  const reason = error.params?.reason;
  if (error.code === 'busy' && reason === 'queueFull') return 'full';
  if (isRelayed) return 'kept';
  if (error.code === 'busy' && reason === 'inTerminal')
    store().notify(tabId, 'submit_blocked', 'dialog');
  else store().notify(tabId, 'submit_failed', '');
  return 'kept';
}

/** `sendMessage` for this engine: true once the daemon took it, sent or queued. */
export async function sendMessage(
  tabId: string,
  text: string,
  images: readonly PendingImage[],
  options: { isRelayed?: boolean } = {},
): Promise<boolean> {
  const handed = await handMessage(tabId, text, images, options);
  return handed === 'sent' || handed === 'queued';
}

/** `sendDraft` for this engine: the box's contents go to the daemon, which queues them if busy. */
export async function sendDraft(tabId: string, isNow: boolean): Promise<SendOutcome> {
  const chat = store().chats[tabId];
  if (chat?.phase !== 'active') return 'kept';
  const draft = readDraft(tabId);
  const text = draft.text.trim();
  if (text === '' && draft.images.length === 0) {
    if (isNow && chat.waiting.length > 0) sendNow(tabId);
    return 'empty';
  }
  const taken = takeDraft(tabId);
  const handed = await handMessage(tabId, text, taken.images, { isNow });
  if (handed === 'kept' || handed === 'full') {
    restoreDraft(tabId, taken);
    return handed;
  }
  // Sent: a launch after this one must not find it in the box again.
  noteRecordChange(tabId, true);
  if (text.startsWith('/') && slashRoute(text) === 'terminal' && !openTerminalElsewhere(tabId)) {
    store().showPane(tabId, 'terminal');
  }
  return handed;
}

/** What waits goes without waiting for the turn: the turn stops, and its end sends the list. */
export function sendNow(tabId: string): void {
  if (store().chats[tabId]?.isRunning) stop(tabId);
}

function joinAhead(first: string, second: string): string {
  return [first, second].filter((part) => part !== '').join('\n');
}

async function imagesOf(tabId: string, images: readonly ChatImage[]): Promise<PendingImage[]> {
  const pending = await Promise.all(images.map((image) => pendingImageOf(tabId, image)));
  return pending.filter((image): image is PendingImage => image !== null);
}

/** Asks for one entry back; resolves to its words and pictures, or null if it did not leave. */
async function unqueue(tabId: string, entry: string, isBackToBox: boolean) {
  changeDaemonChat(tabId, (state) => withdraw(state, entry));
  const outcome = await tryCommand(tabId, 'unqueue', { kind: 'unqueue', entry, isBackToBox });
  if ('result' in outcome && outcome.result.outcome === 'withdrawn') return outcome.result;
  if ('result' in outcome) return null;
  changeDaemonChat(tabId, (state) => unwithdraw(state, entry));
  return null;
}

/** An entry back in the box, its words ahead of what is typed; false when its pictures do not fit. */
export function takeBack(tabId: string, entryId: string): boolean {
  const entry = store().chats[tabId]?.waiting.find((each) => each.id === entryId);
  if (!entry) return true;
  if (readDraft(tabId).images.length + entry.images.length > MAX_IMAGES) return false;
  void unqueue(tabId, entryId, true).then(async (withdrawn) => {
    if (!withdrawn) return;
    const images = await imagesOf(tabId, withdrawn.images);
    setDraftText(tabId, joinAhead(withdrawn.text, readDraft(tabId).text));
    addDraftImages(tabId, images);
  });
  return true;
}

export function discard(tabId: string, entryId: string): void {
  void unqueue(tabId, entryId, false);
}

/** The whole list back in the box, in order, up to the first entry whose pictures do not fit. */
export function takeBackAll(tabId: string): number {
  let room = MAX_IMAGES - readDraft(tabId).images.length;
  const taken: string[] = [];
  for (const entry of store().chats[tabId]?.waiting ?? []) {
    if (entry.images.length > room) break;
    room -= entry.images.length;
    taken.push(entry.id);
  }
  if (taken.length === 0) return 0;
  void (async () => {
    const back = await Promise.all(taken.map((id) => unqueue(tabId, id, true)));
    const texts: string[] = [];
    const images: PendingImage[] = [];
    for (const withdrawn of back) {
      if (!withdrawn) continue;
      if (withdrawn.text !== '') texts.push(withdrawn.text);
      images.push(...(await imagesOf(tabId, withdrawn.images)));
    }
    setDraftText(tabId, joinAhead(texts.join('\n'), readDraft(tabId).text));
    addDraftImages(tabId, images);
  })();
  return taken.length;
}
