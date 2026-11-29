import { RotateCcw } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { taskName } from '@/features/team/orders/taskTitle';
import { toApiError } from '@/ipc/errors';
import type { TeamMergeItem } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { IconButton } from '@/ui/IconButton';
import { announce } from '@/ui/LiveRegion';
import { showToast } from '@/ui/Toast';
import { useRetryMerge } from './useIntegrationChanges';

const RETRYABLE: ReadonlySet<TeamMergeItem['state']> = new Set([
  'conflict',
  'check_failed',
  'failed',
]);

export const isRetryable = (item: Pick<TeamMergeItem, 'state'>) => RETRYABLE.has(item.state);

/**
 * Why `teams.retryMerge` refused, in words the person can act on: a merge or check runs on the
 * branch (a task's start brings the branch in too), a moment later it takes the retry; or the
 * merge has not stopped after all.
 */
export function retryRefusal(error: unknown): 'busy' | 'notRetryable' | null {
  const apiError = toApiError(error);
  if (apiError.code !== 'invalid_request') return null;
  if (apiError.params?.reason === 'busy') return 'busy';
  return apiError.params?.reason === 'not_retryable' ? 'notRetryable' : null;
}

/**
 * 「再合併一次」 (`teams.retryMerge`): a merge that stopped goes back in its place in the queue;
 * an integration task still open is cancelled first. Only for a merge that stopped.
 */
export function RetryMerge({
  item,
  title,
  isCompact = false,
}: {
  item: Pick<TeamMergeItem, 'job' | 'state'>;
  title: string;
  /** In a list: only its icon, named by its tooltip. */
  isCompact?: boolean;
}) {
  const { t } = useTranslation();
  const retry = useRetryMerge();
  const showError = useErrorToast();
  if (!isRetryable(item)) return null;
  const named = taskName(t, title);
  const press = () =>
    retry.mutate(
      { job: item.job },
      {
        onSuccess: () => announce(t('teamsIntegration.retry.done', { title: named })),
        onError: (error) => {
          const reason = retryRefusal(error);
          if (reason) showToast({ title: t(`teamsIntegration.retry.${reason}`), tone: 'warn' });
          else showError(error);
        },
      },
    );
  return isCompact ? (
    <IconButton
      label={t('teamsIntegration.retry.label', { title: named })}
      icon={<RotateCcw />}
      size="small"
      isPending={retry.isPending}
      onPress={press}
    />
  ) : (
    <Button size="small" icon={<RotateCcw />} isPending={retry.isPending} onPress={press}>
      {t('teamsIntegration.retry.button')}
    </Button>
  );
}
