import { FolderSync, RotateCw } from 'lucide-react';
import { useEffect, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import { Button } from '@/ui/Button';
import { EmptyState } from '@/ui/EmptyState';
import { useChatStore } from '../chatStore';
import type { RecordGoneProps } from './RecordGone';
import styles from './RecordGone.module.css';

/**
 * In place of a conversation whose record this computer has, while the account's Linux is not
 * connected to the folder it is in: why it was not started, and trying again. It offers no new
 * conversation: this one is only late.
 */
export function RecordAway({ tabId, isRetrying, onRetry, onClose }: RecordGoneProps) {
  const { t } = useTranslation();
  const root = useRef<HTMLDivElement>(null);
  const count = useChatStore((state) => state.viewers[tabId]?.viewer.queue.length ?? 0);
  // What had the keyboard went away with the conversation: the next Tab goes on from here.
  useEffect(() => {
    if (document.activeElement === document.body) root.current?.focus({ preventScroll: true });
  }, []);
  return (
    <div ref={root} tabIndex={-1} className={styles.state}>
      <EmptyState
        icon={<FolderSync />}
        title={<span role="status">{t('chat.recordAway.title')}</span>}
        description={t('chat.recordAway.body')}
        actions={
          <>
            <Button variant="primary" icon={<RotateCw />} isPending={isRetrying} onPress={onRetry}>
              {t('chat.recordGone.retry')}
            </Button>
            <Button variant="plain" onPress={onClose}>
              {t('terminal.closeTab')}
            </Button>
          </>
        }
        footnote={count > 0 ? t('chat.recordGone.waitingStays', { count }) : undefined}
      />
    </div>
  );
}
