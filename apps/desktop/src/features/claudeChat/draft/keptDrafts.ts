// What was left unsent in a conversation as its tab closed, by its session: opened again, its box
// has it back. The words are saved in this window's storage and outlive the app; pictures and
// files last as long as it runs.
import { create } from 'zustand';
import { createJSONStorage, persist } from 'zustand/middleware';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { useChatStore } from '../chatStore';
import { MAX_PROMPT_CHARS } from '../composerFiles';
import { releaseImage } from '../kit/imageBlobs';
import { ownSession } from '../ownSession';
import { isRecord } from '../wireValues';
import {
  type ComposerDraft,
  EMPTY_DRAFT,
  isSameDraft,
  restoreDraft,
  takeDraft,
} from './draftStore';

const MAX_KEPT = 50;
/** All of them together, well inside what the window may store. */
const MAX_SAVED_CHARS = 500_000;
const SESSION_ID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/;

interface KeptDrafts {
  /** The words, by session; the one kept last at the end. */
  texts: Record<string, string>;
}

/** The newest that fit; one too long for what is left takes no room from those before it. */
function bounded(texts: Record<string, string>): Record<string, string> {
  let room = MAX_SAVED_CHARS;
  const newest = Object.entries(texts).slice(-MAX_KEPT).reverse();
  const fitting = newest.filter(([, text]) => {
    if (text.length > room) return false;
    room -= text.length;
    return true;
  });
  return Object.fromEntries(fitting.reverse());
}

function loaded(persisted: unknown): Record<string, string> {
  if (!isRecord(persisted) || !isRecord(persisted.texts)) return {};
  const entries = Object.entries(persisted.texts).flatMap(([session, text]) =>
    SESSION_ID.test(session) && typeof text === 'string' && text !== ''
      ? [[session, text.slice(0, MAX_PROMPT_CHARS)] as const]
      : [],
  );
  return bounded(Object.fromEntries(entries));
}

export const useKeptDrafts = create<KeptDrafts>()(
  persist(() => ({ texts: {} }), {
    name: 'cm:kept-drafts',
    storage: createJSONStorage(() => localStorage),
    partialize: (state) => ({ texts: state.texts }),
    merge: (persisted, current) => ({ ...current, texts: loaded(persisted) }),
  }),
);

/** What of the drafts kept lasts while the app runs: all but their words. */
const attached = new Map<string, Omit<ComposerDraft, 'text'>>();

function release(session: string): void {
  for (const image of attached.get(session)?.images ?? []) releaseImage(image.preview);
  attached.delete(session);
}

/** The conversation a tab can be opened again from; null while nothing was said in it. */
function conversationOf(tabId: string): string | null {
  const tab = useTerminalStore.getState().tabs[tabId];
  if (!tab?.chat || tab.kind !== 'claude') return null;
  const chat = useChatStore.getState().chats[tabId];
  return (chat ? ownSession(chat, tab) : null) ?? (tab.fork ? null : (tab.resume ?? null));
}

/** Whether what is left unsent in the tab's box is kept as it closes. */
export function isDraftKept(tabId: string): boolean {
  return conversationOf(tabId) !== null;
}

/** The tab is about to close: what its box holds stays for its conversation, once it has one. */
export function keepDraft(tabId: string): void {
  const session = conversationOf(tabId);
  if (!session) return;
  const { text, ...rest } = takeDraft(tabId);
  if (rest.images.length > 0 || rest.files.length > 0 || rest.unsure) {
    release(session);
    attached.set(session, rest);
    for (const oldest of [...attached.keys()].slice(0, -MAX_KEPT)) release(oldest);
  }
  if (text === '') return;
  useKeptDrafts.setState((state) => {
    const { [session]: _before, ...others } = state.texts;
    return { texts: bounded({ ...others, [session]: text }) };
  });
}

function takeKept(session: string): ComposerDraft {
  const text = useKeptDrafts.getState().texts[session] ?? '';
  const rest = attached.get(session) ?? EMPTY_DRAFT;
  attached.delete(session);
  if (text !== '') {
    useKeptDrafts.setState((state) => {
      const { [session]: _taken, ...texts } = state.texts;
      return { texts };
    });
  }
  return { ...rest, text };
}

/** The conversation was deleted: what was written for it goes too. */
export function forgetKeptDraft(session: string): void {
  release(session);
  takeKept(session);
}

// Whatever opens the conversation again (the list, a notification, the start screen) has its box
// as it was left. A tab the background service held comes back with a box of its own.
useTerminalStore.subscribe(({ tabs }, { tabs: before }) => {
  if (tabs === before) return;
  for (const [id, tab] of Object.entries(tabs)) {
    if (before[id] || !tab.chat || tab.held || tab.fork || !tab.resume) continue;
    const kept = takeKept(tab.resume);
    if (!isSameDraft(kept, EMPTY_DRAFT)) restoreDraft(id, kept);
  }
});
