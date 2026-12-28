import { useTranslation } from 'react-i18next';
import type { CrewGoal } from '@/ipc/types';
import { Collapse } from '@/lib/motion/Collapse';
import { Spinner } from '@/ui/Spinner';
import { useWhen } from '../useWhen';
import { Elapsed } from './Elapsed';
import { delayWords, goesOnWords, isReconnecting } from './goalWords';
import styles from './LeadDelay.module.css';

/**
 * Under 駕駛員's box, in one quiet line: what its answer waits for just now and for how long by
 * now, else when it goes on by itself after a turn that failed, else that news waits for the
 * person's word. Nothing while `Reconnecting` says over the box that its program comes back.
 */
export function LeadDelay({ goal }: { goal: CrewGoal }) {
  const { t } = useTranslation();
  const { clock } = useWhen();
  const delay = delayWords(goal, t);
  const goesOn = delay ?? goesOnWords(goal, clock, t);
  const newsWaits = goesOn === null && goal.newsWaits === true;
  const words = newsWaits ? t('crew.goals.newsWaits') : goesOn;
  return (
    <Collapse isOpen={words !== null && !isReconnecting(goal)}>
      <p
        className={styles.delay}
        data-delay={goal.delay?.reason}
        data-news-waits={newsWaits || undefined}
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
