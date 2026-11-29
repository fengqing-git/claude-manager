import { classNames } from '@/ui/classNames';
import type { Slots } from './lineupModel';
import styles from './SeatMarks.module.css';

/** Five bars rising from 低 to 最高, as many lit as the effort's level. Decorative. */
export function EffortBars({
  level,
  isOwn = true,
  className,
}: {
  level: number;
  isOwn?: boolean;
  className?: string;
}) {
  return (
    <span
      className={classNames(styles.bars, className)}
      data-inherited={isOwn ? undefined : ''}
      aria-hidden="true"
    >
      {[1, 2, 3, 4, 5].map((bar) => (
        <i key={bar} data-on={bar <= level ? '' : undefined} />
      ))}
    </span>
  );
}

/** One square per task the member may run here, lit while one runs; a count past four. */
export function SlotMarks({ slots }: { slots: Slots }) {
  if (slots.kind === 'count') {
    return (
      <span className={styles.count} aria-hidden="true">
        {slots.lit}/{slots.total}
      </span>
    );
  }
  return (
    <span className={styles.slots} aria-hidden="true">
      {Array.from({ length: slots.total }, (_, index) => (
        // biome-ignore lint/suspicious/noArrayIndexKey: the squares are positions, not items.
        <i key={index} data-on={index < slots.lit ? '' : undefined} />
      ))}
    </span>
  );
}
