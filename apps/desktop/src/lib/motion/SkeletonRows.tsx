import { classNames } from '@/ui/classNames';
import styles from './SkeletonRows.module.css';

/** Line widths per row, so the placeholder reads like text rather than a grid of bars. */
const WIDTHS: readonly (readonly [number, number])[] = [
  [38, 58],
  [27, 46],
  [44, 64],
  [33, 52],
];

export interface SkeletonRowsProps {
  /** Rows standing in for the list: about as many as usually come. */
  rows?: number;
  /** `list` stands in for a page's `ListGroup`, `settings` for a `SettingsGroup`. */
  variant?: 'list' | 'settings';
  /** What leads each row, like the rows it stands in for. */
  lead?: 'dot' | 'icon' | 'avatar' | 'none';
  /** Said to screen readers while it shows, such as 「正在載入代理伺服器」. */
  label: string;
  className?: string;
}

/**
 * Quiet placeholder rows in the shape of a list that is still loading, at the height its rows
 * will have, so nothing moves when they arrive. It shows only if loading takes a moment.
 */
export function SkeletonRows({
  rows = 3,
  variant = 'list',
  lead = 'none',
  label,
  className,
}: SkeletonRowsProps) {
  return (
    <div
      role="status"
      aria-label={label}
      className={classNames(styles.skeleton, className)}
      data-variant={variant}
    >
      {Array.from({ length: rows }, (_, index) => {
        const [first, second] = WIDTHS[index % WIDTHS.length] ?? [40, 60];
        return (
          // biome-ignore lint/suspicious/noArrayIndexKey: the rows are identical and never move.
          <div key={index} className={styles.row} aria-hidden="true">
            {lead !== 'none' && <span className={styles.lead} data-lead={lead} />}
            <span className={styles.lines}>
              <span className={styles.line} style={{ width: `${first}%` }} />
              {variant === 'list' && (
                <span className={styles.detail} style={{ width: `${second}%` }} />
              )}
            </span>
            <span className={styles.trail} />
          </div>
        );
      })}
      {/* Words in the live region itself, which screen readers announce more surely than a label. */}
      <span className="visually-hidden">{label}</span>
    </div>
  );
}
