// The person's stop, and what it brings back to the box, as Esc in the terminal does: what Claude
// did not have yet, with all that waited behind it, and the message it had said and done nothing
// for.
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { ItemBody } from '@/gen/proto';
import { i18n } from '@/i18n';
import { announce } from '@/ui/LiveRegion';
import { withoutAttachmentNote } from '../attachmentNote';
import { type ChatState, isBusy } from '../chatModel';
import { useChatStore } from '../chatStore';
import { MAX_IMAGES, MAX_PROMPT_CHARS } from '../composerFiles';
import { readDraft, restoreDraft } from '../draft/draftStore';
import { trackTakeBack } from '../queue/takenBack';
import { sayImagesLost } from './backInBox';
import { stop } from './daemonCommands';
import { bringAllBack, isOthersWords } from './daemonQueue';
import { daemonChatOf } from './daemonStore';
import { imagesOf } from './unqueue';
import { whileUnderWay } from './wordsUnderWay';

type UserBody = Extract<ItemBody, { kind: 'user' }>;

/** A stop whose turn is not over yet. `isBeforeTurn`: pressed before that began. */
interface Stopped {
  isBeforeTurn: boolean;
}

/** One a tab: pressed again meanwhile, a stop brings nothing back twice. */
const stops = new Map<string, Stopped>();

/** A message that names a picture the daemon does not have, as one typed in the terminal does. */
const NAMES_PICTURE = /\[Image #\d+\]/;

export function stopTurn(tabId: string): void {
  const chat = useChatStore.getState().chats[tabId];
  stop(tabId);
  // A crew's conversation is no tab: what comes back there goes again by itself.
  if (!chat || !isBusy(chat) || !useTerminalStore.getState().tabs[tabId]) return;
  // A compaction holds no message back: what waits goes once it is over.
  if (chat.compactingSince !== null && !chat.isRunning) return;
  const earlier = stops.get(tabId);
  if (earlier) {
    earlier.isBeforeTurn ||= chat.awaitingTurn;
    return;
  }
  const stopped = { isBeforeTurn: chat.awaitingTurn };
  stops.set(tabId, stopped);
  void bringBackStopped(tabId, stopped).finally(() => stops.delete(tabId));
}

/** The tab's conversation once `is` holds of it; undefined when the tab let it go. */
function chatOnce(tabId: string, is: (chat: ChatState) => boolean): Promise<ChatState | undefined> {
  const now = useChatStore.getState().chats[tabId];
  if (!now || is(now)) return Promise.resolve(now);
  return new Promise((resolve) => {
    const unsubscribe = useChatStore.subscribe(({ chats }) => {
      const chat = chats[tabId];
      if (chat && !is(chat)) return;
      unsubscribe();
      resolve(chat);
    });
  });
}

async function bringBackStopped(tabId: string, stopped: Stopped): Promise<void> {
  for (;;) {
    const chat = await chatOnce(
      tabId,
      (now) => !isBusy(now) || (stopped.isBeforeTurn && !now.awaitingTurn),
    );
    if (!chat) return;
    if (!stopped.isBeforeTurn) break;
    stopped.isBeforeTurn = false;
    // The daemon holds what waited; left there, the next message would take it along.
    if (chat.waiting[0]?.state !== 'failed') continue;
    const { result, moved } = trackTakeBack(tabId, () => bringAllBack(tabId));
    await result;
    if (moved > 0) announce(i18n.t('chat.queue.taken'));
  }
  const message = unanswered(tabId);
  if (message) await whileUnderWay(tabId, bringBackSaid(tabId, message));
}

/**
 * The person's last message, whole, when a stop ended its turn before Claude said or did anything:
 * to have thought about it is neither.
 */
function unanswered(tabId: string): UserBody | null {
  const state = daemonChatOf(tabId);
  let isStopped = false;
  for (const { item } of [...(state?.viewer.entries ?? [])].reverse()) {
    const { body } = item;
    switch (body.kind) {
      case 'user': {
        const { textTotal: total } = body;
        const full = state?.texts[item.id];
        const text = total === undefined ? body.text : full?.total === total ? full.text : null;
        const isPersons = !body.isReport && !body.isAutomatic && text !== null;
        return isStopped && isPersons && !isOthersWords(text) ? { ...body, text } : null;
      }
      case 'notice':
        isStopped ||= body.code === 'turn_stopped';
        break;
      case 'thinking':
      case 'turnEnd':
      case 'taskResult':
      case 'worktree':
        break;
      default:
        return null;
    }
  }
  return null;
}

/** Puts it ahead of what is typed, unless not all of both fits: the conversation has it still. */
async function bringBackSaid(tabId: string, { text, images }: UserBody): Promise<void> {
  if (images.length === 0 && NAMES_PICTURE.test(text)) return;
  const words = withoutAttachmentNote(text);
  const typed = readDraft(tabId);
  const hasRoom =
    typed.images.length + images.length <= MAX_IMAGES &&
    typed.text.length + words.length < MAX_PROMPT_CHARS;
  if (!hasRoom) return;
  const pictures = await imagesOf(tabId, images);
  const dropped = restoreDraft(tabId, { text: words, images: pictures, files: [] });
  sayImagesLost(images.length - pictures.length + dropped);
  announce(i18n.t('chat.queue.taken'));
}
