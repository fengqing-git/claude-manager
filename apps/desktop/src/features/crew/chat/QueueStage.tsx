import { useTranslation } from 'react-i18next';
import type { QueuedStage } from '@/gen/proto';
import { Elapsed } from './Elapsed';
import styles from './QueueStage.module.css';

const STAGES = ['waiting', 'handed', 'backgrounding', 'interrupting', 'compacting'] as const;

/** Where a message for Claude's next step is, in words the app has; one it has none for waits. */
export function stageOf(stage: QueuedStage | undefined): (typeof STAGES)[number] {
  return STAGES.find((known) => known === stage) ?? 'waiting';
}

/** Where an unread message is, and for how long by now: a mark that moves quietly, then the words. */
export function QueueStage({ stage, since }: { stage: QueuedStage | undefined; since: number }) {
  const { t } = useTranslation();
  const at = stageOf(stage);
  return (
    <span className={styles.stage} data-stage={at}>
      <span className={styles.mark} aria-hidden="true" />
      <span role="status">
        <span key={at} className={styles.words}>
          {t(`crew.stage.${at}`)}
        </span>
      </span>
      <Elapsed since={since} />
    </span>
  );
}
