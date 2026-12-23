import { DotsSpinner } from './kit/DotsSpinner';
import styles from './TabActivityMark.module.css';
import type { TabActivity } from './tabActivity';

/**
 * What a Claude tab is up to, as one small mark: at work, waiting for an answer, finished and not
 * seen yet, or done but for its background tasks. For the eye only; the tab says the same in its
 * name and its tooltip.
 */
export function TabActivityMark({ activity }: { activity: TabActivity }) {
  return (
    <span className={styles.mark} data-activity={activity} aria-hidden="true">
      {activity === 'working' ? <DotsSpinner isSmall /> : <span className={styles.dot} />}
    </span>
  );
}
