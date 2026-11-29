import { useTranslation } from 'react-i18next';
import { Button } from '@/ui/Button';
import styles from './WorkspaceNotice.module.css';

/** Changes wait for a restart: the overview's quiet line, with the button that applies them. */
export function RestartNotice({ onRestart }: { onRestart: () => void }) {
  const { t } = useTranslation();
  return (
    <div className={styles.notice} role="status">
      <p className={styles.message}>{t('workspace.restartToApply')}</p>
      <div className={styles.actions}>
        <Button size="small" onPress={onRestart}>
          {t('common.restartNow')}
        </Button>
      </div>
    </div>
  );
}
