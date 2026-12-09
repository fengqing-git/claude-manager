import { useTranslation } from 'react-i18next';
import type { CrewGoal } from '@/ipc/types';
import { Collapse } from '@/lib/motion/Collapse';
import { Spinner } from '@/ui/Spinner';
import { Elapsed } from './Elapsed';
import { delayWords } from './goalWords';
import styles from './LeadDelay.module.css';

/**
 * Under 駕駛員's box, in one quiet line: what its answer waits for just now and for how long by
 * now, else that news waits for the person's word.
 */
export function LeadDelay({ goal }: { goal: CrewGoal }) {
  const { t } = useTranslation();
  const delay = delayWords(goal, t);
  const words = delay ?? (goal.newsWaits ? t('crew.goals.newsWaits') : null);
  return (
    <Collapse isOpen={words !== null}>
      <p
        className={styles.delay}
        data-delay={goal.delay?.reason}
        data-news-waits={(delay === null && goal.newsWaits) || undefined}
      >
        {delay !== null && <Spinner size="small" />}
        <span className={styles.words} role="status">
          {words}
        </span>
        {goal.delay && <Elapsed since={Date.parse(goal.delay.since)} />}
      </p>
    </Collapse>
  );
}
