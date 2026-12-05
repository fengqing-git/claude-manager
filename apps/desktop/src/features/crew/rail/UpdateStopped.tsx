import { RotateCw } from 'lucide-react';
import { useRef } from 'react';
import { useTranslation } from 'react-i18next';
import type { CrewTask } from '@/ipc/types';
import { Collapse } from '@/lib/motion/Collapse';
import { TalkButton } from '../ui/TalkButton';
import styles from './UpdateStopped.module.css';
import { useBatch } from './useBatch';

/** What an update of Claude Manager stopped, and the one press that has all of it go on. */
export function UpdateStopped({ tasks }: { tasks: readonly CrewTask[] }) {
  const { t } = useTranslation();
  const batch = useBatch();
  // It says what it held while it folds away.
  const shown = useRef(tasks.length);
  if (tasks.length > 0) shown.current = tasks.length;
  const words = t('crewRail.update.stopped', { count: shown.current });
  return (
    <Collapse isOpen={tasks.length > 0}>
      <section className={styles.banner} aria-label={words}>
        <RotateCw className={styles.icon} aria-hidden="true" />
        <span className={styles.words}>{words}</span>
        <TalkButton
          size="small"
          isPending={batch.running === 'goOn'}
          onPress={() => batch.run({ action: 'goOn' }, tasks)}
        >
          {t('crewRail.update.continue')}
        </TalkButton>
      </section>
    </Collapse>
  );
}
