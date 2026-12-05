import { Rocket } from 'lucide-react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { TeamMemberRef } from '@/ipc/types';
import { spacedName, tightenPunctuation } from '@/lib/quotes';
import { Spinner } from '@/ui/Spinner';
import { useStartAnyway } from '../lineup/useStartAnyway';
import styles from './StoppedActions.module.css';

/**
 * Under what waits for a nearly full quota to reset: start on it all the same
 * (`crew.endRest`).
 */
export function StartAnyway({ worker, name }: { worker: TeamMemberRef; name: string }) {
  const { t } = useTranslation();
  const anyway = useStartAnyway();
  const isStarting = anyway.isStarting(worker);
  return (
    <div className={styles.actions}>
      <Button
        className={styles.action}
        isPending={isStarting}
        aria-label={tightenPunctuation(
          t('crewRail.wait.startAnywayOn', { name: spacedName(name) }),
        )}
        onPress={() => anyway.start(worker)}
      >
        {isStarting ? <Spinner size="small" /> : <Rocket size={11} aria-hidden="true" />}
        {t('crewRail.wait.startAnyway')}
      </Button>
    </div>
  );
}
