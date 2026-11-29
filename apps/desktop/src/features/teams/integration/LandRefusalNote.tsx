import { CircleAlert } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { TeamIntegration } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { FileList } from './FileList';
import styles from './Integration.module.css';
import type { LandRefusal } from './integrationModel';
import { landRefusalWords } from './integrationWords';

/** Why 「合併到 main」 did not merge, and what to do: a note under the line until dismissed. */
export function LandRefusalNote({
  refusal,
  integration,
  onDismiss,
}: {
  refusal: LandRefusal | null;
  integration: TeamIntegration;
  onDismiss: () => void;
}) {
  const { t } = useTranslation();
  return (
    <div className={styles.refusal} role="alert">
      <CircleAlert className={styles.refusalIcon} aria-hidden="true" />
      <div className={styles.refusalBody}>
        <p className={styles.refusalTitle}>{t('teamsIntegration.land.refusedTitle')}</p>
        <p className={styles.refusalText}>{landRefusalWords(refusal, integration, t)}</p>
        {refusal && refusal.files.length > 0 && (
          <FileList files={refusal.files} total={refusal.count} />
        )}
      </div>
      <Button size="small" variant="plain" onPress={onDismiss}>
        {t('teamsIntegration.land.dismiss')}
      </Button>
    </div>
  );
}
