// Sub-sessions as the person meets them here. The background service runs them: it checks a
// start Claude asks for, starts one the person's own message asked for or a card's Start lets go,
// hands in its brief, and passes its reports back. The app answers the card, opens the tab of a
// sub-session that started (`subSessionAdopt.ts`), and names conversations as Claude hears them.

import { chooseTitle } from '@/features/terminal/conversationLabel';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { useChatStore } from '../chatStore';
import { answerSubSession } from '../viewer/daemonCommands';
import { forgetSubSessionTab, useSubSessionStore } from './subSessionStore';

/**
 * What a conversation goes by when Claude is told of it: the titles of `chooseTitle` but the
 * person's own (which only the list shows), else its folder.
 */
export function conversationTitle(tabId: string): string {
  const chat = useChatStore.getState().chats[tabId];
  const cli = chat?.cliTitle?.session === chat?.sessionId ? (chat?.cliTitle ?? null) : null;
  const title = chooseTitle(
    {
      custom: null,
      cli,
      given: useSubSessionStore.getState().titles[tabId] ?? null,
      said: chat?.title ?? null,
      wasPasted: chat?.isTitlePasted === true,
    },
    'Pasted content',
  );
  return title ?? useTerminalStore.getState().tabs[tabId]?.title ?? '';
}

/** `conversationTitle` as the stores now say: a tab put back is named once its page is read. */
export function useConversationTitle(tabId: string): string {
  const read = () => conversationTitle(tabId);
  useTerminalStore(read);
  useChatStore(read);
  return useSubSessionStore(read);
}

/** The person pressed Start on the card. */
export function startAsked(tabId: string, itemId: string): void {
  answerSubSession(tabId, itemId, true);
}

/** The person pressed Skip on the card. */
export function skipAsked(tabId: string, itemId: string): void {
  answerSubSession(tabId, itemId, false);
}

/** The tab closed: what it held of sub-sessions goes with it. */
export function forgetSubSessions(tabId: string): void {
  forgetSubSessionTab(tabId);
}
