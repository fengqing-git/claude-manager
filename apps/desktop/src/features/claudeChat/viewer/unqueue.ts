// An entry on its way out of the daemon's queue, back to the box or not. Once it left the queue its
// words are only in the daemon's answer: where that says no more than that it left, or never comes
// as the daemon stopped, what the list showed of it is all there is. That stays here until the
// conversation is open again and the daemon says where the message is (`sendState.ts`).
import type { ChatImage } from '@/gen/proto';
import { i18n } from '@/i18n';
import { announce } from '@/ui/LiveRegion';
import { withoutAttachmentNote } from '../attachmentNote';
import type { PendingImage } from '../composerFiles';
import { addDraftImages, restoreDraft, type Went } from '../draft/draftStore';
import { sayEndLost, sayImagesLost } from './backInBox';
import { commandUntilHeard } from './daemonCommands';
import { pendingImageOf } from './daemonContent';
import { linkOf } from './daemonLink';
import { unwithdraw, withdraw } from './daemonState';
import { changeDaemonChat, daemonChatOf } from './daemonStore';
import { isQueuePreview } from './limits';
import { fateOf, sinceWhen } from './sendState';
import type { SentImage } from './viewState';
import { whileUnderWay } from './wordsUnderWay';

/** This window's copies of the pictures it sent, by id. */
type Own = Readonly<Record<string, SentImage>>;

/** What comes back of an entry. */
interface Back {
  text: string;
  images: readonly ChatImage[];
  /** Held here, for the tab lets go of its own as the conversation goes on. */
  own?: Own;
  /** Its text is only the start of it. */
  isCut?: boolean;
}

/** An entry as the list shows it, and how to ask after it once it shows there no more. */
interface Listed extends Back {
  went: Went;
}

/** By tab, entries taken back while nobody could say whether they left the queue. */
const unheard = new Map<string, readonly Listed[]>();

function listedIn(tabId: string, entry: string): Listed | null {
  const state = daemonChatOf(tabId);
  const found = state?.viewer.queue.find(({ id }) => id === entry);
  if (!state || !found) return null;
  const { key, text, images } = found;
  const went = { key, sent: text, at: sinceWhen(tabId, text), epoch: null };
  return { text, images, own: state.view.sentImages, isCut: isQueuePreview(text), went };
}

/**
 * Takes one entry out of the queue, and off the list at once; resolves to its words and pictures
 * for the box, or null when it is deleted or did not leave.
 */
export async function unqueue(
  tabId: string,
  entry: string,
  isBackToBox: boolean,
): Promise<Back | null> {
  const listed = isBackToBox ? listedIn(tabId, entry) : null;
  changeDaemonChat(tabId, (state) => withdraw(state, entry));
  const action = { kind: 'unqueue', entry, isBackToBox } as const;
  const outcome = await commandUntilHeard(tabId, 'unqueue', action);
  if ('result' in outcome) {
    const { result } = outcome;
    // An engine started anew since knows that it left, and none of its words.
    if (result.outcome !== 'withdrawn') return listed;
    const { text, images } = result;
    // The answer names the pictures the daemon still has: this window may hold the others.
    return listed ? { ...listed, text, isCut: false } : { text, images };
  }
  changeDaemonChat(tabId, (state) => unwithdraw(state, entry));
  if (listed && outcome.isUnsure) keepUnheard(tabId, listed);
  return null;
}

function keepUnheard(tabId: string, listed: Listed): void {
  unheard.set(tabId, [...(unheard.get(tabId) ?? []), listed]);
}

/** Once the conversation is open, asks after what nobody could tell of: what left comes back. */
export function settleUnheard(tabId: string): Promise<void> {
  const entries = unheard.get(tabId);
  if (!entries || !linkOf(tabId)?.isOpen) return Promise.resolve();
  unheard.delete(tabId);
  return whileUnderWay(tabId, bringBackLeft(tabId, entries));
}

async function bringBackLeft(tabId: string, entries: readonly Listed[]): Promise<void> {
  const back = await Promise.all(
    entries.map(async (listed) => {
      const fate = await fateOf(tabId, listed.went);
      if (fate === 'pending') keepUnheard(tabId, listed);
      return fate === 'withdrawn' || fate === 'unknown' ? listed : null;
    }),
  );
  if (back.every((entry) => entry === null)) return;
  await putInBox(tabId, back);
  announce(i18n.t('chat.queue.taken'));
}

/** The tab closed. */
export function forgetUnheard(tabId: string): void {
  unheard.delete(tabId);
}

export async function imagesOf(
  tabId: string,
  images: readonly ChatImage[],
  own?: Own,
): Promise<PendingImage[]> {
  const pending = await Promise.all(
    images.map((image) => pendingImageOf(tabId, image, own?.[image.id])),
  );
  return pending.filter((image): image is PendingImage => image !== null);
}

/** Puts what came back in the box, in order, ahead of what is typed there. */
export async function putInBox(tabId: string, back: readonly (Back | null)[]): Promise<void> {
  const texts: string[] = [];
  const images: PendingImage[] = [];
  let held = 0;
  let isAnyCut = false;
  for (const entry of back) {
    if (!entry) continue;
    const words = withoutAttachmentNote(entry.text, entry.isCut);
    if (words !== '') texts.push(words);
    isAnyCut ||= entry.isCut === true;
    held += entry.images.length;
    images.push(...(await imagesOf(tabId, entry.images, entry.own)));
  }
  if (texts.length > 0) restoreDraft(tabId, { text: texts.join('\n'), images: [], files: [] });
  // The person may have added others to the box meanwhile.
  const refused = addDraftImages(tabId, images);
  sayImagesLost(held - images.length + refused);
  if (isAnyCut) sayEndLost();
}
