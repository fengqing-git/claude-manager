// Whether a chat tab can give its place to another opened from it, or start over elsewhere: it
// ends then, and any message still in it with it.
import { isUnsaid } from './chatModel';
import { useChatStore } from './chatStore';
import { EMPTY_DRAFT, isSameDraft, readDraft } from './draft/draftStore';
import { areWordsUnderWay } from './viewer/wordsUnderWay';

/** Nothing was said in it, nothing runs, and no message waits to go in or is on its way. */
export function isUnsaidTab(tabId: string): boolean {
  const chat = useChatStore.getState().chats[tabId];
  return chat !== undefined && isUnsaid(chat) && !areWordsUnderWay(tabId);
}

/** Nor is anything in its box: closing it loses no words. */
export function isUnusedTab(tabId: string): boolean {
  return isUnsaidTab(tabId) && isSameDraft(readDraft(tabId), EMPTY_DRAFT);
}
