import { useContext, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { type ChatItem, type ChatState, isBusy } from '../chatModel';
import { useChatStore } from '../chatStore';
import { sendMessage } from '../composerSend';
import { ReadOnlyContext } from '../stopped/readOnly';

/** A turn's numbers, how a background task ended, what did not go: none is said in the conversation. */
function isAside(item: ChatItem): boolean {
  if (item.kind === 'notice') return item.code === 'submit_failed';
  return item.kind === 'turn_summary' || item.kind === 'task_result';
}

/** Nothing was said since `id`. */
function isLastSaid(chat: ChatState | undefined, id: string): boolean {
  return chat?.items.findLast((item) => !isAside(item))?.id === id;
}

/** Nothing was said since `id`, and the conversation is free to take a message. */
function waitsAt(chat: ChatState | undefined, id: string): boolean {
  if (chat?.phase !== 'active' || isBusy(chat)) return false;
  if (chat.waiting.length > 0 || chat.terminalMenu || chat.attention) return false;
  return isLastSaid(chat, id);
}

/**
 * Going on after a turn that failed for a moment's trouble. Claude is told to go on, not given the
 * message again: what it did before the trouble would be done twice.
 */
export function useGoOn(tabId: string | undefined, id: string) {
  const { t } = useTranslation();
  const isReadOnly = useContext(ReadOnlyContext);
  const isFree = useChatStore(
    (state) => !isReadOnly && waitsAt(tabId ? state.chats[tabId] : undefined, id),
  );
  const isLast = useChatStore((state) => isLastSaid(tabId ? state.chats[tabId] : undefined, id));
  const [sending, setSending] = useState<'no' | 'asked' | 'taken'>('no');
  const goOn = async () => {
    if (!tabId || sending !== 'no') return;
    setSending('asked');
    const isTaken = await sendMessage(tabId, t('chat.turnFailed.goOnWords'), []);
    setSending(isTaken ? 'taken' : 'no');
  };
  return { isLast, isOffered: isFree && sending !== 'taken', isAsked: sending === 'asked', goOn };
}
