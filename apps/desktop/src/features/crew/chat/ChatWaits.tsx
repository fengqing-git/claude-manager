import { SquareTerminal } from 'lucide-react';
import type { ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import { useShallow } from 'zustand/react/shallow';
import { useOpenWebLink } from '@/features/accounts/browser/webLinks';
import type { ChatItem } from '@/features/claudeChat/chatModel';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { RequestCard, type RequestItem } from '@/features/claudeChat/PermissionCard';
import { useCloseMenu } from '@/features/claudeChat/useCloseMenu';
import { Banner } from '@/ui/Banner';
import { TalkButton } from '../ui/TalkButton';
import { useWhen } from '../useWhen';
import styles from './ChatWaits.module.css';
import { showPane } from './chatPane';

const NO_ITEMS: readonly ChatItem[] = [];

const isPending = (item: ChatItem): item is RequestItem =>
  item.kind === 'request' && item.state === 'pending';

/** Whether the conversation asks the person something: `ChatWaits` shows what. */
export function useIsAsking(chatKey: string): boolean {
  return useChatStore((state) => {
    const chat = state.chats[chatKey];
    return chat !== undefined && (chat.attention !== null || chat.items.some(isPending));
  });
}

/**
 * What a conversation waits on the person for, over its box, as a chat tab shows it: each card
 * Claude Code asks (a question, a permission, a plan to approve) to answer right here, and a
 * question it asks only in the terminal.
 */
export function ChatWaits({ chatKey, notice }: { chatKey: string; notice?: ReactNode }) {
  const openWebLink = useOpenWebLink();
  const { t } = useTranslation();
  const pending = useChatStore(
    useShallow((state) => (state.chats[chatKey]?.items ?? NO_ITEMS).filter(isPending)),
  );
  const attention = useChatStore((state) => state.chats[chatKey]?.attention ?? null);
  if (pending.length === 0 && attention === null && !notice) return null;
  return (
    <div className={styles.waits}>
      {notice}
      {pending.map((item, index) => (
        <RequestCard
          key={item.id}
          tabId={chatKey}
          item={item}
          position={index + 1}
          total={pending.length}
          onLink={(url) => openWebLink(url)}
        />
      ))}
      {pending.length === 0 && attention !== null && (
        <Banner
          icon={<SquareTerminal />}
          actions={
            <TalkButton size="small" onPress={() => showPane(chatKey, 'terminal')}>
              {t('chat.showTerminal')}
            </TalkButton>
          }
        >
          {attention.isExpired === true ? t('chat.permissionExpired') : t('chat.inTerminal')}
        </Banner>
      )}
    </div>
  );
}

/** A menu the chat cannot show has held the terminal a while: nothing goes in until it closes. */
export function MenuNotice({
  chatKey,
  name,
  since,
}: {
  chatKey: string;
  name: string;
  since: string;
}) {
  const { t } = useTranslation();
  const when = useWhen();
  const menu = useCloseMenu(chatKey);
  return (
    <Banner
      tone="warn"
      icon={<SquareTerminal />}
      actions={
        <>
          <TalkButton size="small" onPress={() => showPane(chatKey, 'terminal')}>
            {t('chat.showTerminal')}
          </TalkButton>
          <TalkButton
            size="small"
            variant="primary"
            isPending={menu.isPending}
            onPress={() => void menu.close()}
          >
            {t('chat.menu.close')}
          </TalkButton>
        </>
      }
    >
      <span className={styles.title}>{t('crew.menu.title', { name })}</span>
      <span className={styles.body}>{t('crew.menu.body', { time: when.clock(since) })}</span>
    </Banner>
  );
}
