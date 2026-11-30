import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { announce } from '@/ui/LiveRegion';
import { showToast } from '@/ui/Toast';
import { showChatPane } from './bridgeSession';
import type { ChatItem } from './chatModel';
import { useChatStore } from './chatStore';
import { closeTerminalMenu } from './terminalMenu';
import { isDaemonTab } from './viewer/engineSwitch';

type Notice = Extract<ChatItem, { kind: 'notice' }>;

/** A menu holds the conversation's terminal, and this row is where to close it. */
export interface MenuOffer {
  /** The message it turned away goes again by itself once it closes (the daemon's engine). */
  isResent: boolean;
}

function isBlockedByDialog(item: ChatItem): item is Notice {
  return item.kind === 'notice' && item.code === 'submit_blocked' && item.detail === 'dialog';
}

/**
 * Whether `item`, a message turned away, offers to close the menu that holds the terminal: only
 * the latest one does, and only while the menu still holds it.
 */
export function useMenuOffer(tabId: string | undefined, item: Notice): MenuOffer | null {
  const isOffered = useChatStore((state) => {
    const chat = tabId ? state.chats[tabId] : undefined;
    if (!chat?.terminalMenu || !isBlockedByDialog(item)) return false;
    return chat.items.findLast(isBlockedByDialog)?.id === item.id;
  });
  if (!isOffered || !tabId) return null;
  return { isResent: isDaemonTab(tabId) };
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
        announce(t(isDaemonTab(tabId) ? 'chat.menu.resending' : 'chat.menu.closed'));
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
