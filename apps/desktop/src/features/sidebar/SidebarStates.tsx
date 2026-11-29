import type { ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import { Button } from '@/ui/Button';
import styles from './ConversationSidebar.module.css';

const BARS = [62, 78, 54, 46, 70, 58, 66];

/** While the list is read the first time: a few quiet bars where rows will be. */
export function ListSkeleton() {
  return (
    <div className={styles.skeleton} aria-hidden="true">
      {BARS.map((width) => (
        <span key={width} style={{ width: `${width}%` }} />
      ))}
    </div>
  );
}

export function ListFailed({ onRetry }: { onRetry(): void }) {
  const { t } = useTranslation();
  return (
    <div className={styles.failed}>
      <p>{t('sidebar.failed')}</p>
      <Button size="small" onPress={onRetry}>
        {t('common.retry')}
      </Button>
    </div>
  );
}

export function ListEmpty({
  query,
  hiddenHeadless,
  onShowHeadless,
}: {
  query: string;
  /** Conversations that ran headless, left out of the list right now. */
  hiddenHeadless: number;
  onShowHeadless(): void;
}) {
  const { t } = useTranslation();
  if (query || hiddenHeadless === 0) {
    return (
      <p className={styles.empty} role="status">
        {query ? t('sidebar.search.none', { query }) : t('sidebar.empty')}
      </p>
    );
  }
  // Nothing but scripts and handed-out tasks here: say so, a click from showing them.
  return (
    <div className={styles.emptyHidden}>
      <p role="status">{t('sidebar.filter.onlyHeadless', { count: hiddenHeadless })}</p>
      <Button size="small" onPress={onShowHeadless}>
        {t('sidebar.filter.showHeadless')}
      </Button>
    </div>
  );
}

/** A quiet line about the list itself: how fresh it is, or that more exist than are listed. */
export function ListNote({ icon, children }: { icon: ReactNode; children: ReactNode }) {
  return (
    <p className={styles.note}>
      {icon}
      {children}
    </p>
  );
}
