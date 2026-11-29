import { Hourglass } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { Button } from '@/ui/Button';
import { ProgressBar } from '@/ui/ProgressBar';
import styles from './UpdateWaitStatus.module.css';
import { cancelUpdateWait, useUpdateWait } from './updateWaitStore';
import { useWaitWords } from './waitWords';

/**
 * The wait in the update sheet and on the required-update screen, which has no banner above
 * it: what it waits for, with the way to stop waiting; installing; or what came of it.
 */
export function UpdateWaitStatus({ version }: { version: string }) {
  const { t } = useTranslation();
  const wait = useUpdateWait();
  const words = useWaitWords(wait);
  if (!words || wait.kind === 'idle' || wait.version !== version) return null;
  switch (wait.kind) {
    case 'waiting':
      return (
        <div className={styles.status} role="status">
          <Hourglass className={styles.icon} aria-hidden="true" />
          <span className={styles.words}>
            <span className={styles.text}>{words.text}</span>
            {words.detail && <span className={styles.detail}>{words.detail}</span>}
          </span>
          <Button size="small" onPress={cancelUpdateWait}>
            {t('appUpdate.cancelWait')}
          </Button>
        </div>
      );
    case 'installing':
      return <ProgressBar label={words.text} detail={words.detail ?? undefined} isIndeterminate />;
    case 'stopped':
      return (
        <p className={styles.note} role="status">
          {words.text}
          {t('common.listSeparator')}
          {words.detail}
        </p>
      );
    case 'failed':
      return <ErrorNotice error={wait.error} />;
  }
}
