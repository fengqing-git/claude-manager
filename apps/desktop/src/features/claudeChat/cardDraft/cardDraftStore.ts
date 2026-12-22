// What is half done on a waiting card, kept outside React as the message box's draft is
// (draft/draftStore), so it survives a look at the terminal or at another tab. It goes once the
// card's answer has reached the daemon, the card no longer waits, or its tab closes.
import { create } from 'zustand';
import type { ChatState } from '../chatModel';
import { useChatStore } from '../chatStore';
import type { PlanFollowMode } from '../plan/planFollowUp';
import type { Picked } from '../QuestionCard';

export interface CardDraft {
  /** What is picked and written so far, one for each of a question card's questions. */
  picks: readonly Picked[];
  /** The mode picked for the work after a plan. */
  mode: PlanFollowMode;
  /** The words for Claude that go with a refusal, and whether their field is open. */
  note: string;
  isNoting: boolean;
}

type CardDrafts = Readonly<Record<string, Partial<CardDraft>>>;

/** By tab, then by card. */
export const useCardDraftStore = create<{ drafts: Readonly<Record<string, CardDrafts>> }>()(() => ({
  drafts: {},
}));

const NOTHING: Partial<CardDraft> = {};

export function readCardDraft(tabId: string, cardId: string): Partial<CardDraft> {
  return useCardDraftStore.getState().drafts[tabId]?.[cardId] ?? NOTHING;
}

function changeCardDraft(tabId: string, cardId: string, patch: Partial<CardDraft>): void {
  const next = { ...readCardDraft(tabId, cardId), ...patch };
  useCardDraftStore.setState(({ drafts }) => ({
    drafts: { ...drafts, [tabId]: { ...drafts[tabId], [cardId]: next } },
  }));
}

/** One part of a card's draft, undefined until it is set, and what sets it. */
export function useCardDraft<Part extends keyof CardDraft>(
  tabId: string,
  cardId: string,
  part: Part,
): [Partial<CardDraft>[Part] | undefined, (value: CardDraft[Part]) => void] {
  const value = useCardDraftStore((state) => state.drafts[tabId]?.[cardId]?.[part]);
  return [value, (next) => changeCardDraft(tabId, cardId, { [part]: next } as Partial<CardDraft>)];
}

/**
 * Whether a card may still be answered with what is kept for it. A conversation with nothing in
 * it is still being read; an answer on its way may come back, and the card with it.
 */
function isKept(chat: ChatState, answering: object | undefined, cardId: string): boolean {
  if (chat.items.length === 0 || (answering && cardId in answering)) return true;
  return chat.items.some(
    (item) => item.kind === 'request' && item.id === cardId && item.state === 'pending',
  );
}

useChatStore.subscribe((state, previous) => {
  if (state.chats === previous.chats) return;
  const { drafts } = useCardDraftStore.getState();
  const kept = Object.entries(drafts).flatMap(([tabId, cards]): [string, CardDrafts][] => {
    const chat = state.chats[tabId];
    if (!chat) return [];
    if (chat === previous.chats[tabId]) return [[tabId, cards]];
    const answering = state.viewers[tabId]?.answering;
    const waiting = Object.entries(cards).filter(([cardId]) => isKept(chat, answering, cardId));
    if (waiting.length === Object.keys(cards).length) return [[tabId, cards]];
    return waiting.length > 0 ? [[tabId, Object.fromEntries(waiting)]] : [];
  });
  const isSame =
    kept.length === Object.keys(drafts).length &&
    kept.every(([tabId, cards]) => cards === drafts[tabId]);
  if (!isSame) useCardDraftStore.setState({ drafts: Object.fromEntries(kept) });
});
