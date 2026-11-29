import { Copy, FileText, RotateCw } from 'lucide-react';
import { useId } from 'react';
import { useTranslation } from 'react-i18next';
import { currentLanguage } from '@/i18n';
import { describeError } from '@/i18n/errorText';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button } from '@/ui/Button';
import { InlineError } from '@/ui/InlineError';
import styles from './ServiceRecovery.module.css';
import type { ServiceRecoveryState } from './useServiceRecovery';

/**
 * When retrying doesn't help: restart the background service, or keep what went wrong for a
 * report. Reporting itself waits for the service, in Settings; the shell holds no account tokens.
 */
export function ServiceRecovery({ recovery }: { recovery: ServiceRecoveryState }) {
  const { t, i18n } = useTranslation();
  const titleId = useId();
  const { restart } = recovery;
  const failure = restart.phase === 'failed' ? restart.error : null;
  const failureText = failure ? describeError(failure, currentLanguage()) : null;
  return (
    <section className={styles.recovery} aria-labelledby={titleId}>
      <h2 id={titleId} className={styles.title}>
        {t('authGate.recovery.title')}
      </h2>
      <p className={styles.text}>{t('authGate.recovery.body')}</p>
      <Button
        className={styles.restart}
        icon={<RotateCw />}
        isPending={recovery.isRestarting}
        onPress={recovery.askToRestart}
      >
        {t('authGate.recovery.restart')}
      </Button>
      {/* Present before anything is said in it, so the change is announced. */}
      <div className={styles.outcome} role="status">
        {recovery.isRestarting && <p className={styles.progress}>{t('authGate.restarting')}</p>}
        {failure && failureText && (
          <InlineError
            className={styles.failure}
            title={t('authGate.restartFailed')}
            hint={
              failureText.hint
                ? `${failureText.title}${i18n.language === 'en' ? '. ' : '。'}${failureText.hint}`
                : failureText.title
            }
            details={{ code: failure.code, message: failure.message }}
          />
        )}
      </div>
      <hr className={styles.separator} />
      <p className={styles.note}>{t('authGate.recovery.report')}</p>
      <p className={styles.note}>{t('authGate.recovery.meanwhile')}</p>
      <div className={styles.actions}>
        <Button size="small" icon={<FileText />} onPress={recovery.revealLogs}>
          {t('authGate.recovery.showLogs')}
        </Button>
        <Button
          size="small"
          icon={<Copy />}
          isPending={recovery.isCopying}
          onPress={() => void recovery.copyDiagnostics()}
        >
          {t('authGate.recovery.copyDiagnostics')}
        </Button>
      </div>
      <AlertDialog
        isOpen={recovery.isConfirming}
        onOpenChange={recovery.setConfirming}
        icon={<RotateCw />}
        title={t('authGate.restartDialog.title')}
        actions={(close) => (
          <>
            <Button onPress={close} autoFocus>
              {t('common.cancel')}
            </Button>
            <Button variant="primary" onPress={() => void recovery.restartService()}>
              {t('authGate.restartDialog.confirm')}
            </Button>
          </>
        )}
      >
        <p>{t('authGate.restartDialog.body')}</p>
      </AlertDialog>
    </section>
  );
}
