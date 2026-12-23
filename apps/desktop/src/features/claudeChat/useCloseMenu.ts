import { useContext, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { announce } from '@/ui/LiveRegion';
import { showToast } from '@/ui/Toast';
import { showChatPane } from './chatActions';
import type { ChatItem } from './chatModel';
import { useChatStore } from './chatStore';
import { ReadOnlyContext } from './stopped/readOnly';
import { closeTerminalMenu } from './terminalMenu';

type Notice = Extract<ChatItem, { kind: 'notice' }>;

function isBlockedByDialog(item: ChatItem): item is Notice {
  return item.kind === 'notice' && item.code === 'submit_blocked' && item.detail === 'dialog';
}

/**
 * Whether `item`, a message turned away, offers to close the menu that holds the terminal: only
 * the latest one does, and only while the menu still holds it. The message goes again by itself
 * once the menu closes.
 */
export function useMenuOffer(tabId: string | undefined, item: Notice): boolean {
  const isReadOnly = useContext(ReadOnlyContext);
  return useChatStore((state) => {
    const chat = tabId && !isReadOnly ? state.chats[tabId] : undefined;
    if (!chat?.terminalMenu || !isBlockedByDialog(item)) return false;
    return chat.items.findLast(isBlockedByDialog)?.id === item.id;
  });
}

/** Closes the menu that holds `tabId`'s terminal, and says what became of it. */
export function useCloseMenu(tabId: string) {
  const { t } = useTranslation();
  const [isPending, setIsPending] = useState(false);
  const close = async () => {
    if (isPending) return;
    setIsPending(true);
    const outcome = await closeTerminalMenu(tabId);
    setIsPending(false);
    switch (outcome) {
      case 'closed':
        announce(t('chat.menu.resending'));
        break;
      case 'answerThere':
        // Esc would decline what waits there: the person answers it in the terminal.
        showToast({ title: t('chat.menu.answerThere'), tone: 'warn' });
        showChatPane(tabId, 'terminal');
        break;
      case 'gone':
        showToast({ title: t('chat.menu.gone') });
        break;
      case 'failed':
        showToast({ title: t('chat.menu.failed'), tone: 'warn' });
        break;
    }
  };
  return { close, isPending };
}
