import { LayoutGrid, RotateCw, SearchX, Store, WifiOff } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { toApiError } from '@/ipc/errors';
import { Button } from '@/ui/Button';
import { EmptyState } from '@/ui/EmptyState';
import styles from './CatalogStates.module.css';

/** Cards in the grid's own shape while the first page comes, shown only if it takes a beat. */
export function CatalogSkeleton({ cards = 6 }: { cards?: number }) {
  const { t } = useTranslation();
  return (
    <div role="status" className={styles.skeleton}>
      {Array.from({ length: cards }, (_, index) => (
        // biome-ignore lint/suspicious/noArrayIndexKey: identical placeholders that never move.
        <div key={index} className={styles.card} aria-hidden="true">
          <span className={styles.icon} />
          <span className={styles.lines}>
            <span className={styles.line} style={{ width: `${48 + ((index * 17) % 30)}%` }} />
            <span className={styles.detail} style={{ width: `${34 + ((index * 11) % 24)}%` }} />
          </span>
          <span className={styles.summary} />
          <span className={styles.summaryShort} style={{ width: `${54 + ((index * 13) % 30)}%` }} />
          <span className={styles.foot} />
        </div>
      ))}
      <span className="visually-hidden">{t('store.list.loading')}</span>
    </div>
  );
}

/** The store has no plugins at all yet: nowhere else to look, so nothing to press. */
export function EmptyStore() {
  const { t } = useTranslation();
  return (
    <div className={styles.center} aria-live="polite">
      <EmptyState
        icon={<Store />}
        title={t('store.empty.title')}
        description={t('store.empty.hint')}
      />
    </div>
  );
}

export interface NoResultsProps {
  query: string;
  onClear: () => void;
}

/** Nothing matches: say what was looked for, and offer the way back. */
export function NoResults({ query, onClear }: NoResultsProps) {
  const { t } = useTranslation();
  return (
    <div className={styles.center} aria-live="polite">
      <EmptyState
        icon={query ? <SearchX /> : <LayoutGrid />}
        title={query ? t('store.list.noResults', { query }) : t('store.list.emptyCategory')}
        description={query ? t('store.list.noResultsHint') : undefined}
        actions={
          <Button onPress={onClear}>
            {query ? t('store.search.clear') : t('store.list.showAll')}
          </Button>
        }
      />
    </div>
  );
}

export interface LoadFailedProps {
  error: unknown;
  onRetry: () => void;
}

/**
 * The list didn't come. With no way to the store it reads as being offline, calmly, with a
 * button to try again; anything else is explained by the shared error text.
 */
export function LoadFailed({ error, onRetry }: LoadFailedProps) {
  const { t } = useTranslation();
  const apiError = toApiError(error);
  if (apiError.code === 'server_unreachable') {
    return (
      <div className={styles.center} aria-live="polite">
        <EmptyState
          icon={<WifiOff />}
          title={t('store.offline.title')}
          description={t('store.offline.hint')}
          actions={
            <Button icon={<RotateCw />} onPress={onRetry}>
              {t('common.retry')}
            </Button>
          }
        />
      </div>
    );
  }
  return (
    <div className={styles.notice}>
      <ErrorNotice error={apiError} title={t('store.list.failed')} retry={onRetry} />
    </div>
  );
}
