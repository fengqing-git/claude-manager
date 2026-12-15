// The box and the waiting list of a tab on the daemon's engine: a message goes as one `send`
// (the daemon types it into the terminal, or queues it while Claude works), and the list is the
// daemon's queue, which an entry leaves by `unqueue`, back to the box or not. An entry taken back
// leaves the list at once and comes back if the daemon would not let it go.
import { pluginWords } from '@/features/plugins/pluginWords';
import type { ApiError, ChatImage } from '@/gen/proto';
import { withAttachments, withoutAttachmentNote } from '../attachmentNote';
import { useChatStore } from '../chatStore';
import {
  MAX_IMAGES,
  MAX_PROMPT_CHARS,
  type PendingFile,
  type PendingImage,
} from '../composerFiles';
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
import { canRetry, stop, tryCommand } from './daemonCommands';
import { addFile, addImage, pendingImageOf } from './daemonContent';
import { unwithdraw, withdraw } from './daemonState';
import { changeDaemonChat } from './daemonStore';

const store = () => useChatStore.getState();

/** What became of a message handed to the daemon. */
export type Handed = 'sent' | 'queued' | 'kept' | 'full';

/**
 * Hands one message to the daemon: its pictures and files first, then the `send`, which names the
 * files after the words. `now` stops a running turn and sends it next. Anything refused says why
 * in the conversation and leaves it unsent.
 */
export async function handMessage(
  tabId: string,
  text: string,
  images: readonly PendingImage[],
  {
    files = [],
    isNow = false,
    isRelayed = false,
  }: { files?: readonly PendingFile[]; isNow?: boolean; isRelayed?: boolean } = {},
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
  const paths: string[] = [];
  for (const file of files) {
    const added = await addFile(tabId, file);
    if (added.path === null) {
      store().notify(tabId, added.isDiskFull ? 'disk_full' : 'file_failed', '');
      return 'kept';
    }
    paths.push(added.path);
  }
  const message = withAttachments(text, paths);
  // Cut, it could end in half a path or note: it stays whole, for the person to shorten.
  if (message !== text && message.length > MAX_PROMPT_CHARS) {
    store().notify(tabId, 'message_too_long', '');
    return 'kept';
  }
  const when = isNow ? 'now' : 'queue';
  const outcome = await tryCommand(tabId, 'send', {
    kind: 'send',
    text: message,
    images: ids,
    when,
  });
  if ('result' in outcome) return outcome.result.outcome === 'queued' ? 'queued' : 'sent';
  const { error } = outcome;
  if (error.code === 'busy' && error.params?.reason === 'queueFull') return 'full';
  if (isRelayed) return 'kept';
  noteRefusal(tabId, error);
  return 'kept';
}

/** Says in the conversation why the daemon would not take it. */
function noteRefusal(tabId: string, { code, params }: ApiError): void {
  if (code === 'busy' && params?.reason === 'inTerminal')
    store().notify(tabId, 'submit_blocked', 'dialog');
  else store().notify(tabId, 'submit_failed', '');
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
  if (text === '' && draft.images.length === 0 && draft.files.length === 0) {
    if (isNow && chat.waiting.length > 0) sendNow(tabId);
    return 'empty';
  }
  const taken = takeDraft(tabId);
  const handed = await handMessage(tabId, text, taken.images, { files: taken.files, isNow });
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

/**
 * What waits goes without waiting for the turn: the turn stops, and its end sends the list. With
 * no turn running, a message that did not go in is sent again, where the daemon can.
 */
export function sendNow(tabId: string): void {
  const chat = store().chats[tabId];
  if (chat?.isRunning) stop(tabId);
  else if (chat?.waiting[0]?.state === 'failed' && canRetry(tabId)) void retry(tabId);
}

async function retry(tabId: string): Promise<void> {
  const outcome = await tryCommand(tabId, 'retry', { kind: 'retry' });
  if ('error' in outcome) noteRefusal(tabId, outcome.error);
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
    setDraftText(tabId, joinAhead(withoutAttachmentNote(withdrawn.text), readDraft(tabId).text));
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
    // A plugin's words never become the person's to send.
    if (pluginWords(entry.text)) continue;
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
      const words = withoutAttachmentNote(withdrawn.text);
      if (words !== '') texts.push(words);
      images.push(...(await imagesOf(tabId, withdrawn.images)));
    }
    setDraftText(tabId, joinAhead(texts.join('\n'), readDraft(tabId).text));
    addDraftImages(tabId, images);
  })();
  return taken.length;
}
