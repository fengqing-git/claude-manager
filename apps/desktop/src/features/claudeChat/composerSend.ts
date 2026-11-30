import { inputTerminal, readTerminalTail } from '@/features/terminal/terminalRegistry';
import { fillPrompt, noteHandover, showChatPane, uploadImage } from './bridgeSession';
import { isBusy } from './chatModel';
import { useChatStore } from './chatStore';
import { type PendingImage, sanitizeForPaste } from './composerFiles';
import { readDraft, restoreDraft, takeDraft } from './draft/draftStore';
import { noteRecordChange } from './hosting/recordSignals';
import { hasMention } from './mention/mentions';
import { dialogClosed } from './modelDialog';
import { enqueue, MAX_WAITING, sendNow } from './queue/waitingQueue';
import { slashRoute } from './slashRoutes';
import { noteBoxFilled, noteDialogRefusal } from './terminalMenu';
import * as daemon from './viewer/daemonChat';
import { isDaemonTab } from './viewer/engineSwitch';

// Every message goes into the terminal's own box, as a person enters it: the CLI keeps a file
// checkpoint, which `/rewind` restores, only for a prompt entered there, and a plugin's own prompt
// attaches no images, expands no `@` mention and runs no command. Words are filled in by the
// plugin, since a paste of several lines reaches Claude marked as pasted text; they are pasted
// only when the plugin cannot fill. Images are pasted as paths, which the CLI attaches; commands
// are pasted.

const ATTACH_WAIT_MS = 4000;
const ATTACH_POLL_MS = 100;
const PASTE_START = '\u001b[200~';
const PASTE_END = '\u001b[201~';
const ENTER = '\r';

function toBase64(file: Blob): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onerror = () => reject(reader.error);
    reader.onload = () => resolve(String(reader.result).replace(/^data:[^,]*,/, ''));
    reader.readAsDataURL(file);
  });
}

const sleep = (milliseconds: number) =>
  new Promise((resolve) => window.setTimeout(resolve, milliseconds));

async function waitForAttachment(tabId: string, count: number): Promise<boolean> {
  const deadline = Date.now() + ATTACH_WAIT_MS;
  while (Date.now() < deadline) {
    const seen = readTerminalTail(tabId, 12).match(/\[Image #\d+\]/g)?.length ?? 0;
    if (seen >= count) return true;
    await sleep(ATTACH_POLL_MS);
  }
  return false;
}

function typeIntoTerminal(tabId: string, text: string): void {
  inputTerminal(tabId, `${PASTE_START}${sanitizeForPaste(text)}${PASTE_END}`);
}

/** Each image saved in Linux and its path pasted, once the CLI shows it attached. */
async function attachImages(tabId: string, images: readonly PendingImage[]): Promise<boolean> {
  let attached = 0;
  for (const image of images) {
    const path = await uploadImage(tabId, image.id, image.ext, await toBase64(image.file));
    if (!path) return false;
    typeIntoTerminal(tabId, path);
    attached += 1;
    if (!(await waitForAttachment(tabId, attached))) return false;
  }
  return true;
}

/** Words opening the box with `!` or `#` would switch it to bash or memory mode; a space won't. */
function asPrompt(words: string): string {
  return /^\s*[!#]/.test(words) ? ` ${words.trimStart()}` : words;
}

/**
 * The words into the terminal's box: replacing it when they go alone, after the photos already
 * there when they go with some. A trailing space keeps the CLI's own `@` menu from taking the
 * Enter. False when the box could not take them now.
 */
async function enterWords(
  tabId: string,
  text: string,
  withImages: boolean,
  isRelayed: boolean,
): Promise<boolean> {
  const words = sanitizeForPaste(text);
  const outcome = withImages
    ? await fillPrompt(tabId, ` ${words} `, 'append')
    : await fillPrompt(tabId, `${asPrompt(words)} `, 'replace');
  if (outcome === 'filled') {
    noteBoxFilled(tabId);
    return true;
  }
  // Pasted, the words would join whatever the person left in the terminal's box.
  if (outcome === 'unavailable' && !isRelayed) {
    // As these words were pasted before the plugin could fill the box.
    const tail = hasMention(text) ? ' ' : '';
    typeIntoTerminal(tabId, withImages ? ` ${words}${tail}` : `${asPrompt(words)}${tail}`);
    return true;
  }
  if (!isRelayed) useChatStore.getState().notify(tabId, 'submit_blocked', outcome);
  if (outcome === 'dialog') noteDialogRefusal(tabId);
  return false;
}

/**
 * Sends what the composer holds; false leaves it there so nothing the person wrote is lost.
 * `isRelayed`: the app sends it on another's behalf and tries again later, so it goes only into an
 * empty box the plugin fills, and a box that would not take it says nothing.
 */
export async function sendMessage(
  tabId: string,
  text: string,
  images: readonly PendingImage[],
  { isRelayed = false }: { isRelayed?: boolean } = {},
): Promise<boolean> {
  // The daemon types it into the terminal's box itself.
  if (isDaemonTab(tabId)) return daemon.sendMessage(tabId, text, images, { isRelayed });
  const store = useChatStore.getState();
  const isCommand = text.startsWith('/');
  try {
    await dialogClosed(tabId);
    if (!(await attachImages(tabId, images))) {
      store.notify(tabId, 'image_failed', '');
      return false;
    }
    if (isCommand && images.length === 0) typeIntoTerminal(tabId, text);
    else if (text && !(await enterWords(tabId, text, images.length > 0, isRelayed))) return false;
    store.addSentImages(
      tabId,
      images.map((image) => image.preview),
    );
    await sleep(ATTACH_POLL_MS);
    // Busy before the Enter: the turn it starts may be heard of at once.
    if (images.length > 0 || !isCommand) noteHandover(tabId);
    inputTerminal(tabId, ENTER);
    return true;
  } catch {
    if (images.length > 0) store.notify(tabId, 'image_failed', '');
    return false;
  }
}

/** What became of the box's contents. */
export type SendOutcome = 'sent' | 'queued' | 'kept' | 'full' | 'empty';

/**
 * Takes the tab's draft out, then sends it or, while busy, queues it. 'kept' and 'full' put it
 * back ahead of anything typed since. Slash commands are never held: the terminal runs them or
 * holds them itself. `now` also sends what waits at once, stopping a running turn.
 */
export async function sendDraft(
  tabId: string,
  options: { now?: boolean } = {},
): Promise<SendOutcome> {
  if (isDaemonTab(tabId)) return daemon.sendDraft(tabId, options.now === true);
  const chat = useChatStore.getState().chats[tabId];
  if (chat?.phase !== 'active') return 'kept';
  const draft = readDraft(tabId);
  const text = draft.text.trim();
  if (text === '' && draft.images.length === 0) {
    if (options.now && chat.waiting.length > 0) sendNow(tabId);
    return 'empty';
  }
  const isCommand = text.startsWith('/');
  // Behind anything already waiting, so messages reach Claude in the order they were written.
  if (!isCommand && (isBusy(chat) || chat.waiting.length > 0)) {
    if (chat.waiting.length >= MAX_WAITING) {
      if (options.now) sendNow(tabId);
      return 'full';
    }
    enqueue(tabId, text, takeDraft(tabId).images);
    noteRecordChange(tabId, true);
    if (options.now || !isBusy(chat)) sendNow(tabId);
    return 'queued';
  }
  const taken = takeDraft(tabId);
  if (!(await sendMessage(tabId, text, taken.images))) {
    restoreDraft(tabId, taken);
    return 'kept';
  }
  // Sent: a launch after this one must not find it in the box again.
  noteRecordChange(tabId, true);
  if (isCommand && slashRoute(text) === 'terminal') showChatPane(tabId, 'terminal');
  return 'sent';
}
