import { ShieldPlus } from 'lucide-react';
import { useId } from 'react';
import { useTranslation } from 'react-i18next';
import { AbilityList } from '@/features/store/parts/AbilityList';
import type { DevPreview } from '@/ipc/types';
import { Button } from '@/ui/Button';
import styles from './DevPluginRow.module.css';

/**
 * A new build that may do more than the version that runs: what it adds, and 「允許」 to
 * install it. Until then the version before goes on running.
 */
export function WaitingNotice({
  waiting,
  isInstalling,
  onAllow,
}: {
  waiting: DevPreview;
  isInstalling: boolean;
  onAllow: () => void;
}) {
  const { t } = useTranslation();
  const titleId = useId();
  return (
    <section className={styles.waiting} aria-labelledby={titleId}>
      <div className={styles.waitingHead}>
        <ShieldPlus aria-hidden="true" />
        <h4 id={titleId} className={styles.waitingTitle}>
          {t('developer.plugins.waiting.title', { version: waiting.plugin.version })}
        </h4>
      </div>
      <AbilityList abilities={waiting.added} variant="page" className={styles.added} />
      <div className={styles.waitingActions}>
        <Button size="small" variant="primary" isPending={isInstalling} onPress={onAllow}>
          {t('developer.plugins.waiting.allow')}
        </Button>
      </div>
    </section>
  );
}
