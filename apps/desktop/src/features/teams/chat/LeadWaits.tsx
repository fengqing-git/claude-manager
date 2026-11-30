import { SquareTerminal } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { useShallow } from 'zustand/react/shallow';
import type { ChatItem } from '@/features/claudeChat/chatModel';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { RequestCard, type RequestItem } from '@/features/claudeChat/PermissionCard';
import { useCloseMenu } from '@/features/claudeChat/useCloseMenu';
import { useHost } from '@/ipc/DaemonProvider';
import type { TeamGoal } from '@/ipc/types';
import { Banner } from '@/ui/Banner';
import { useWhen } from '../words';
import styles from './LeadWaits.module.css';
import { useOpenLeadTerminal } from './leadTerminalNav';
import { TalkButton } from './TalkButton';

const NO_ITEMS: readonly ChatItem[] = [];

/**
 * What 監工's conversation waits on the person for, over its box, as a chat tab shows it: each
 * card Claude Code asks (a question, a permission, a plan to approve) to answer right here, a
 * question it asks only in the terminal, and a menu that has held the terminal for a while.
 */
export function LeadWaits({ chatKey, goal }: { chatKey: string; goal: TeamGoal }) {
  const host = useHost();
  const pending = useChatStore(
    useShallow((state) =>
      (state.chats[chatKey]?.items ?? NO_ITEMS).filter(
        (item): item is RequestItem => item.kind === 'request' && item.state === 'pending',
      ),
    ),
  );
  const attention = useChatStore((state) => state.chats[chatKey]?.attention ?? null);
  const hasMenu = goal.menuSince !== undefined;
  if (pending.length === 0 && attention === null && !hasMenu) return null;
  return (
    <div className={styles.waits}>
      {hasMenu && <MenuNotice chatKey={chatKey} goal={goal} />}
      {pending.map((item, index) => (
        <RequestCard
          key={item.id}
          tabId={chatKey}
          item={item}
          position={index + 1}
          total={pending.length}
          onLink={(url) => void host.openExternal(url)}
        />
      ))}
      {pending.length === 0 && attention !== null && (
        <InTerminal goal={goal.id} isExpired={attention.isExpired === true} />
      )}
    </div>
  );
}

/** Claude Code asks in the terminal what this view was not given: the way there. */
function InTerminal({ goal, isExpired }: { goal: string; isExpired: boolean }) {
  const { t } = useTranslation();
  const open = useOpenLeadTerminal(goal);
  return (
    <Banner
      icon={<SquareTerminal />}
      actions={
        <TalkButton size="small" onPress={open}>
          {t('chat.showTerminal')}
        </TalkButton>
      }
    >
      {isExpired ? t('chat.permissionExpired') : t('chat.inTerminal')}
    </Banner>
  );
}

/** A menu the chat cannot show has held 監工's terminal a while: nothing goes in until it closes. */
function MenuNotice({ chatKey, goal }: { chatKey: string; goal: TeamGoal }) {
  const { t } = useTranslation();
  const when = useWhen();
  const open = useOpenLeadTerminal(goal.id);
  const menu = useCloseMenu(chatKey);
  const name = goal.lead?.name ?? t('teams.composer.lead');
  return (
    <Banner
      tone="warn"
      icon={<SquareTerminal />}
      actions={
        <>
          <TalkButton size="small" onPress={open}>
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
      <span className={styles.title}>{t('teams.menu.title', { name })}</span>
      <span className={styles.body}>
        {t('teams.menu.body', { time: when.clock(goal.menuSince ?? '') })}
      </span>
    </Banner>
  );
}
