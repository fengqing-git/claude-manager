import { PackageX, RotateCw, WifiOff } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { currentLanguage } from '@/i18n';
import { describeError } from '@/i18n/errorText';
import { toApiError } from '@/ipc/errors';
import { Button } from '@/ui/Button';
import { EmptyState } from '@/ui/EmptyState';
import styles from './PageProblem.module.css';

export interface PageProblemProps {
  error: unknown;
  onRetry: () => void;
  onBack: () => void;
}

/** A plugin's page that can't be shown: gone from the store, offline, or something else. */
export function PageProblem({ error, onRetry, onBack }: PageProblemProps) {
  const { t } = useTranslation();
  const apiError = toApiError(error);
  const { title, hint } = describeError(apiError, currentLanguage());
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
  if (
    apiError.code === 'not_found' ||
    apiError.code === 'plugin_unavailable' ||
    apiError.code === 'store_closed'
  ) {
    return (
      <div className={styles.center}>
        <EmptyState
          icon={<PackageX />}
          title={title}
          description={hint}
          actions={<Button onPress={onBack}>{t('store.page.backToStore')}</Button>}
        />
      </div>
    );
  }
  return (
    <div className={styles.notice}>
      <ErrorNotice error={apiError} title={t('store.page.failed')} retry={onRetry} />
    </div>
  );
}
