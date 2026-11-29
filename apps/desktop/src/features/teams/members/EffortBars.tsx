import styles from './EffortBars.module.css';
import { effortLevel } from './liveSheetModel';

/** Reasoning effort as five rising bars, as many lit as the effort is high. Decorative. */
export function EffortBars({ effort }: { effort: string | undefined }) {
  const lit = effortLevel(effort);
  return (
    <span className={styles.bars} aria-hidden="true">
      {[1, 2, 3, 4, 5].map((bar) => (
        <i key={bar} data-on={bar <= lit || undefined} />
      ))}
    </span>
  );
}
