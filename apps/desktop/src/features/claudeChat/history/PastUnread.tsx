import { History, RotateCw, SquareTerminal } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { Button } from '@/ui/Button';
import { EmptyState } from '@/ui/EmptyState';
import { useChatStore } from '../chatStore';
import { showEarlier } from '../viewer/daemonWatch';
import styles from './PastUnread.module.css';
import type { AwaitedProblem } from './useAwaitedPast';
import { useRetry } from './useRetry';

const WORDS = {
  waiting: { title: 'chat.history.past.waiting', detail: 'chat.history.past.waitingDetail' },
  unread: { title: 'chat.history.past.unread', detail: 'chat.history.past.unreadDetail' },
  nothing: { title: 'chat.history.past.nothing', detail: 'chat.history.past.nothingDetail' },
} as const satisfies Record<AwaitedProblem, { title: string; detail: string }>;

/**
 * In place of a conversation whose past did not come: what keeps it away, and the two ways on.
 * It stays while the past is asked for again by itself, and gives way once some of it comes.
 */
export function PastUnread({
  tabId,
  problem,
  onShowTerminal,
}: {
  tabId: string;
  problem: AwaitedProblem;
  onShowTerminal: () => void;
}) {
  const { t } = useTranslation();
  const isLoading = useChatStore((state) => state.chats[tabId]?.isLoadingHistory === true);
  const { isPending, retry } = useRetry(isLoading, () => showEarlier(tabId));
  const { title, detail } = WORDS[problem];
  return (
    <div className={styles.state}>
      <EmptyState
        headingLevel={3}
        icon={<History />}
        title={<span role="status">{t(title)}</span>}
        description={t(detail)}
        actions={
          <>
            <Button variant="primary" icon={<RotateCw />} isPending={isPending} onPress={retry}>
              {t('chat.history.past.retry')}
            </Button>
            <Button icon={<SquareTerminal />} onPress={onShowTerminal}>
              {t('chat.history.past.terminal')}
            </Button>
          </>
        }
      />
    </div>
  );
}
