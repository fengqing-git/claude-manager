import { useTranslation } from 'react-i18next';
import { describeAccountError } from '@/features/accounts/hiddenProxy';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { currentLanguage } from '@/i18n';
import type { ApiError, InstanceView } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { InlineError } from '@/ui/InlineError';
import styles from './MoveDiskSheet.module.css';

interface Props {
  view: InstanceView;
  /** Why it couldn't start there; null when the sheet opened after the fact. */
  error: ApiError | null;
  /** Why going back didn't work. */
  backError: ApiError | null;
}

/**
 * The account is at its new place but has not started there: what happened, and that the
 * original files are still there to go back to. The sheet's buttons decide.
 */
export function MoveStartFailed({ view, error, backError }: Props) {
  const { t } = useTranslation();
  const format = useFormat();
  const { name } = view.instance;
  const { oldDisk } = view.status;
  return (
    <div className={styles.form} role="alert">
      {error ? (
        <InlineError
          title={t('disks.move.startFailed.title', { name })}
          hint={
            <span className={styles.hint}>
              <span>{describeAccountError(error, view, currentLanguage()).title}</span>
              <span>{t('disks.move.startFailed.hint')}</span>
            </span>
          }
          details={{ code: error.code, message: error.message, detail: error.params?.detail }}
        />
      ) : (
        <InlineError tone="warn" title={t('disks.move.waitsForStart', { name })} />
      )}
      {oldDisk?.canGoBack && (
        <p className={styles.facts}>
          {t('disks.move.choice', { size: format.bytes(oldDisk.bytes) })}
        </p>
      )}
      {backError && <ErrorNotice error={backError} instanceId={view.instance.id} />}
    </div>
  );
}
