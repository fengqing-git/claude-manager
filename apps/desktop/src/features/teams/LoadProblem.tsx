import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { toApiError } from '@/ipc/errors';
import { classNames } from '@/ui/classNames';
import styles from './LoadProblem.module.css';

/**
 * What a view says when what it shows could not be read, with the way to read it again: the
 * daemon may not have the method yet, or the connection may have dropped.
 */
export function LoadProblem({
  error,
  title,
  onRetry,
  isCompact = false,
}: {
  error: unknown;
  title: string;
  onRetry: () => void;
  isCompact?: boolean;
}) {
  const { t } = useTranslation();
  return (
    <div className={classNames(styles.problem, isCompact && styles.compact)} role="alert">
      <ErrorNotice
        error={toApiError(error)}
        title={title}
        extraActions={[{ id: 'retry', label: t('teams.retry'), onPress: onRetry }]}
      />
    </div>
  );
}
