import { useTranslation } from 'react-i18next';
import { useDialogs } from '@/app/dialogs';
import { currentLanguage } from '@/i18n';
import { describeError } from '@/i18n/errorText';
import { useFormat, useNow } from '@/lib/useFormat';
import { Button } from '@/ui/Button';
import { SettingsRow } from '@/ui/SettingsGroup';
import { ReleasesPageButton } from './ReleasesPageButton';
import { useReleaseMeta } from './UpdateDetails';
import styles from './UpdateSettingsRow.module.css';
import { useUpdateWait } from './updateWaitStore';
import { checkFailureKey, useAppUpdate } from './useAppUpdate';
import { useWaitWords } from './waitWords';

/** 「設定 › 關於與診斷」: whether a newer version exists, and the way to check or get it. */
export function UpdateSettingsRow() {
  const { t } = useTranslation();
  const dialogs = useDialogs();
  const format = useFormat();
  const now = useNow(60_000);
  const update = useAppUpdate();
  const meta = useReleaseMeta(update);
  const wait = useUpdateWait();
  const waitWords = useWaitWords(wait);
  const { step, latest, status, isChecking, error, checkFailure } = update;

  let primary: string | null;
  let secondary: string | null = null;
  let tone: 'danger' | undefined;
  if (!status) {
    primary = null;
  } else if (
    (wait.kind === 'waiting' || wait.kind === 'installing') &&
    wait.version === latest?.version &&
    waitWords
  ) {
    primary = waitWords.text;
    secondary = waitWords.detail;
  } else if (isChecking) {
    primary = t('appUpdate.checking');
  } else if (latest && step === 'downloading') {
    primary = t('appUpdate.downloadingRow', {
      version: latest.version,
      percent: update.percent ?? 0,
    });
  } else if (latest && step === 'ready') {
    primary = t('appUpdate.ready', { version: latest.version });
    secondary = meta;
  } else if (latest) {
    primary = t('appUpdate.available', { version: latest.version });
    secondary = meta;
  } else if (checkFailure) {
    primary = t('appUpdate.checkFailed');
    secondary = t(checkFailureKey(checkFailure));
  } else if (error) {
    primary = describeError(error, currentLanguage()).title;
    tone = 'danger';
  } else {
    primary = t('appUpdate.upToDate');
    secondary = status.checkedAt
      ? t('appUpdate.checkedAgo', { time: format.relative(status.checkedAt, now) })
      : null;
  }

  return (
    <SettingsRow label={t('appUpdate.row')}>
      <span className={styles.value} role="status">
        {primary && (
          <span className={styles.primary} data-tone={tone}>
            {primary}
          </span>
        )}
        {secondary && <span className={styles.secondary}>{secondary}</span>}
      </span>
      {latest ? (
        <Button size="small" onPress={() => dialogs.open({ kind: 'update' })}>
          {t('appUpdate.open')}
        </Button>
      ) : (
        <span className={styles.actions}>
          {checkFailure && !isChecking && <ReleasesPageButton />}
          <Button size="small" isPending={isChecking} onPress={update.check}>
            {t('appUpdate.check')}
          </Button>
        </span>
      )}
    </SettingsRow>
  );
}
