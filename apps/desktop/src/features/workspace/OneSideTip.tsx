import { Lightbulb } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { dismissOneSideTip } from '@/app/uiPreferences';
import { Button } from '@/ui/Button';
import styles from './OneSideTip.module.css';

/** Said once, the first time a person starts an account on one side: why one at a time. */
export function OneSideTip() {
  const { t } = useTranslation();
  return (
    <div className={styles.tip} role="note">
      <Lightbulb aria-hidden="true" className={styles.icon} />
      <p className={styles.text}>{t('startChoice.tip.text')}</p>
      <Button size="small" variant="plain" className={styles.dismiss} onPress={dismissOneSideTip}>
        {t('startChoice.tip.dismiss')}
      </Button>
    </div>
  );
}
