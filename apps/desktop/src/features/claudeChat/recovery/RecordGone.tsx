import { FileQuestionMark, MessageSquarePlus, RotateCw } from 'lucide-react';
import { useEffect, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import { Button } from '@/ui/Button';
import { EmptyState } from '@/ui/EmptyState';
import { useChatStore } from '../chatStore';
import styles from './RecordGone.module.css';
import { startAnew } from './startAnew';
import { waitingWords } from './waitingWords';

export interface RecordGoneProps {
  tabId: string;
  /** It is being taken up once more. */
  isRetrying: boolean;
  onRetry: () => void;
  onClose: () => void;
}

/**
 * In place of a conversation whose record Claude Code cannot find: what may have happened, trying
 * again, and a new one in the same folder. That one never starts by itself: it would look as if
 * what was said here had been wiped.
 */
export function RecordGone({ tabId, isRetrying, onRetry, onClose }: RecordGoneProps) {
  const { t } = useTranslation();
  const root = useRef<HTMLDivElement>(null);
  const queue = useChatStore((state) => state.viewers[tabId]?.viewer.queue);
  // What had the keyboard went away with the conversation: the next Tab goes on from here.
  useEffect(() => {
    if (document.activeElement === document.body) root.current?.focus({ preventScroll: true });
  }, []);
  const count = queue?.length ?? 0;
  const movesOrStays =
    queue && waitingWords(queue) ? 'chat.recordGone.waitingMoves' : 'chat.recordGone.waitingStays';
  return (
    <div ref={root} tabIndex={-1} className={styles.state}>
      <EmptyState
        icon={<FileQuestionMark />}
        title={<span role="status">{t('chat.recordGone.title')}</span>}
        description={t('chat.recordGone.body')}
        actions={
          <>
            <Button variant="primary" icon={<RotateCw />} isPending={isRetrying} onPress={onRetry}>
              {t('chat.recordGone.retry')}
            </Button>
            <Button
              icon={<MessageSquarePlus />}
              isDisabled={isRetrying}
              onPress={() => startAnew(tabId)}
            >
              {t('chat.recordGone.startNew')}
            </Button>
            <Button variant="plain" onPress={onClose}>
              {t('terminal.closeTab')}
            </Button>
          </>
        }
        footnote={count > 0 ? t(movesOrStays, { count }) : undefined}
      />
    </div>
  );
}
