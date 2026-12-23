import { X } from 'lucide-react';
import { useEffect, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import { isCopyRestrictedError } from '@/features/accounts/copyRestriction';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { useErrorActions } from '@/features/errors/useErrorActions';
import type { ApiError, InstanceId } from '@/ipc/types';
import { Button } from '@/ui/Button';
import styles from './TabFailure.module.css';

export interface TabFailureProps {
  instanceId: InstanceId;
  error: ApiError;
  /** It is being tried again. */
  isRetrying: boolean;
  /** Opens the tab again, starting its account first when that is down. */
  onRetry: () => void;
  onClose: () => void;
}

/**
 * In place of a tab that could not open: why, and what to do about it. When that is starting the
 * account again, the reason's own button does it and the tab goes on, with no 「重試」 beside it.
 */
export function TabFailure({ instanceId, error, isRetrying, onRetry, onClose }: TabFailureProps) {
  const { t } = useTranslation();
  const root = useRef<HTMLDivElement>(null);
  const context = { instanceId, retry: onRetry, isRetrying, sandboxOnly: true };
  const isOffered = useErrorActions(error, context).some((action) => action.isRetry);
  // What had the keyboard went away with the tab's screen, or with the reason before this one:
  // the next Tab goes on from here.
  // biome-ignore lint/correctness/useExhaustiveDependencies: once per reason
  useEffect(() => {
    if (document.activeElement === document.body) root.current?.focus({ preventScroll: true });
  }, [error]);
  return (
    <div ref={root} tabIndex={-1} className={styles.failure}>
      <div role="alert">
        <ErrorNotice error={error} title={t('terminal.failedTitle')} {...context} />
      </div>
      <div className={styles.actions}>
        {/* A copy the company keeps stopped here would only fail again. */}
        {!isOffered && !isCopyRestrictedError(error) && (
          <Button size="small" isPending={isRetrying} onPress={onRetry}>
            {t('common.retry')}
          </Button>
        )}
        <Button size="small" variant="plain" icon={<X />} onPress={onClose}>
          {t('terminal.closeTab')}
        </Button>
      </div>
    </div>
  );
}
