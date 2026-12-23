// The box and the waiting list of a tab on the daemon's engine: a message goes as one `send`
// (the daemon types it into the terminal, or queues it while Claude works), and the list is the
// daemon's queue, which an entry leaves by `unqueue`, back to the box or not. An entry taken back
// leaves the list at once and comes back if the daemon would not let it go.
import { beginsAsPluginWords } from '@/features/plugins/pluginWords';
import type { ApiError, ChatImage } from '@/gen/proto';
import { i18n } from '@/i18n';
import { showToast } from '@/ui/Toast';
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
  unsureSendOf,
} from '../draft/draftStore';
import { noteRecordChange } from '../hosting/recordSignals';
import { slashRoute } from '../slashRoutes';
import { REPORT_HEAD } from '../subSession/subSessionModel';
import { openTerminalElsewhere } from '../terminalOpeners';
import { canRetry, commandUntilHeard, stop, tryCommand } from './daemonCommands';
import { addFile, addImage, pendingImageOf } from './daemonContent';
import { actionKey } from './daemonLink';
import { saysUnsure, unwithdraw, withdraw } from './daemonState';
import { changeDaemonChat, daemonChatOf } from './daemonStore';
import { type NotSent, whyNotSent } from './notSent';
import { isSaid, keepUnsure, type Went } from './unsureSend';
import { whileUnderWay } from './wordsUnderWay';

const store = () => useChatStore.getState();

/** What became of a message handed to the daemon; how it went, when it may have it all the same. */
export type Handed = 'sent' | 'queued' | 'kept' | 'full' | { went: Went };

/**
 * Hands one message to the daemon: its pictures and files first, then the `send`, which names the
 * files after the words. `now` stops a running turn and sends it next. Anything refused says why
 * in the conversation and leaves it unsent. One that may have gone before goes under `key` again;
 * with no connection still, what the conversation says of it stands.
 */
export async function handMessage(
  tabId: string,
  text: string,
  images: readonly PendingImage[],
  {
    files = [],
    isNow = false,
    isRelayed = false,
    key: before,
  }: {
    files?: readonly PendingFile[];
    isNow?: boolean;
    isRelayed?: boolean;
    key?: string;
  } = {},
): Promise<Handed> {
  const key = before ?? actionKey('send');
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
  const at = Date.now();
  const action = { kind: 'send', text: message, images: ids, when } as const;
  const outcome = await tryCommand(tabId, 'send', action, key);
  if ('result' in outcome) return outcome.result.outcome === 'queued' ? 'queued' : 'sent';
  const { error, isUnsure } = outcome;
  if (error.code === 'busy' && error.params?.reason === 'queueFull') return 'full';
  if (isRelayed) return 'kept';
  if (isUnsure) return { went: { key, sent: message, at } };
  const isToldOf = before !== undefined && saysUnsure(daemonChatOf(tabId));
  if (!isToldOf || error.code !== 'disconnected') noteRefusal(tabId, error);
  return 'kept';
}

function noteNotSent(tabId: string, why: NotSent | ''): void {
  store().notify(tabId, 'submit_failed', why);
}

/** Says in the conversation why the daemon would not take it. */
function noteRefusal(tabId: string, error: ApiError): void {
  if (error.code === 'busy' && error.params?.reason === 'inTerminal')
    store().notify(tabId, 'submit_blocked', 'dialog');
  else noteNotSent(tabId, whyNotSent(error));
}

/** `sendMessage` for this engine: true once the daemon took it, sent or queued. */
export async function sendMessage(
  tabId: string,
  text: string,
  images: readonly PendingImage[],
  options: { isRelayed?: boolean } = {},
): Promise<boolean> {
  const handed = await handMessage(tabId, text, images, options);
  // Not from the box, where it would wait to be looked for.
  if (typeof handed === 'object') noteNotSent(tabId, 'disconnected');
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
  const before = unsureSendOf(taken);
  const handing = handMessage(tabId, text, taken.images, {
    files: taken.files,
    isNow,
    ...(before ? { key: before.key } : {}),
  });
  const given = await whileUnderWay(tabId, handing);
  if (typeof given === 'object' && !isSaid(tabId, given.went)) {
    keepUnsure(tabId, taken, before ?? given.went);
    noteNotSent(tabId, 'unsure');
    return 'kept';
  }
  const handed = typeof given === 'object' ? 'sent' : given;
  if (handed === 'kept' || handed === 'full') {
    restoreDraft(tabId, taken);
    return handed;
  }
  // Sent: a launch after this one must not find it in the box again.
  noteRecordChange(tabId, true);
  // One that waits its turn in the queue has nothing to show there yet.
  const opensScreen = handed === 'sent' && slashRoute(text, chat.commands) === 'terminal';
  if (opensScreen && !openTerminalElsewhere(tabId)) store().showPane(tabId, 'terminal');
  return handed;
}

/**
 * What waits goes without waiting for the turn, or for a compaction: that stops, and its end sends
 * the list. One that did not go in is sent again, where the daemon can: at once, or once a running
 * turn ends.
 */
export function sendNow(tabId: string): void {
  const chat = store().chats[tabId];
  if (!chat) return;
  const [head] = chat.waiting;
  const isAtWork = chat.isRunning || chat.compactingSince !== null;
  if (head && canRetry(tabId) && (head.state === 'failed' || !isAtWork)) void retry(tabId);
  else if (isAtWork) stop(tabId);
}

async function retry(tabId: string): Promise<void> {
  const outcome = await tryCommand(tabId, 'retry', { kind: 'retry' });
  if ('error' in outcome) noteRefusal(tabId, outcome.error);
}

function joinAhead(first: string, second: string): string {
  return [first, second].filter((part) => part !== '').join('\n');
}

export async function imagesOf(
  tabId: string,
  images: readonly ChatImage[],
): Promise<PendingImage[]> {
  const pending = await Promise.all(images.map((image) => pendingImageOf(tabId, image)));
  return pending.filter((image): image is PendingImage => image !== null);
}

/** Pictures of a message taken back that could not be had: the message left the list already. */
export function sayImagesLost(count: number): void {
  if (count === 0) return;
  showToast({
    title: i18n.t('chat.queue.imagesLost', { count }),
    tone: 'warn',
    leavesBoxFree: true,
  });
}

/** Asks for one entry back; resolves to its words and pictures, or null if it did not leave. */
async function unqueue(tabId: string, entry: string, isBackToBox: boolean) {
  changeDaemonChat(tabId, (state) => withdraw(state, entry));
  // Once it left the queue, its words are only in the daemon's answer.
  const action = { kind: 'unqueue', entry, isBackToBox } as const;
  const outcome = await commandUntilHeard(tabId, 'unqueue', action);
  if ('result' in outcome && outcome.result.outcome === 'withdrawn') return outcome.result;
  if ('result' in outcome) return null;
  changeDaemonChat(tabId, (state) => unwithdraw(state, entry));
  return null;
}

/** Brings entries back to the box, in order, ahead of what is typed there. */
async function bringBack(tabId: string, entries: readonly string[]): Promise<void> {
  const back = await Promise.all(entries.map((id) => unqueue(tabId, id, true)));
  const texts: string[] = [];
  const images: PendingImage[] = [];
  let held = 0;
  for (const withdrawn of back) {
    if (!withdrawn) continue;
    const words = withoutAttachmentNote(withdrawn.text);
    if (words !== '') texts.push(words);
    held += withdrawn.images.length;
    images.push(...(await imagesOf(tabId, withdrawn.images)));
  }
  setDraftText(tabId, joinAhead(texts.join('\n'), readDraft(tabId).text));
  addDraftImages(tabId, images);
  sayImagesLost(held - images.length);
}

/** An entry back in the box, its words ahead of what is typed; false when its pictures do not fit. */
export function takeBack(tabId: string, entryId: string): boolean {
  const entry = store().chats[tabId]?.waiting.find((each) => each.id === entryId);
  if (!entry) return true;
  if (readDraft(tabId).images.length + entry.images.length > MAX_IMAGES) return false;
  void whileUnderWay(tabId, bringBack(tabId, [entryId]));
  return true;
}

export function discard(tabId: string, entryId: string): void {
  void unqueue(tabId, entryId, false);
}

/** A plugin's words and a sub-session's report never become the person's to send. */
export function isOthersWords(text: string): boolean {
  return beginsAsPluginWords(text) || text.startsWith(REPORT_HEAD);
}

/** The entries the box takes, in order, up to the first whose pictures do not fit. */
function takenByBox(tabId: string): string[] {
  let room = MAX_IMAGES - readDraft(tabId).images.length;
  const taken: string[] = [];
  for (const entry of store().chats[tabId]?.waiting ?? []) {
    if (isOthersWords(entry.text)) continue;
    if (entry.images.length > room) break;
    room -= entry.images.length;
    taken.push(entry.id);
  }
  return taken;
}

/** The whole list back in the box; returns how many entries go. */
export function takeBackAll(tabId: string): number {
  const taken = takenByBox(tabId);
  if (taken.length > 0) void whileUnderWay(tabId, bringBack(tabId, taken));
  return taken.length;
}

/** The whole list back in the box, once it is there. */
export async function bringAllBack(tabId: string): Promise<void> {
  const taken = takenByBox(tabId);
  if (taken.length > 0) await whileUnderWay(tabId, bringBack(tabId, taken));
}
