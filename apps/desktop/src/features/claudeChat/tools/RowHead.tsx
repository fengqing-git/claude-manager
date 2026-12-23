import { ChevronRight } from 'lucide-react';
import type { ReactNode } from 'react';
import { ICON_SM } from '../kit/icons';
import { useHint } from '../kit/useHint';
import styles from './RowHead.module.css';

/**
 * The 28px line a call or a group of calls is told in: its picture, what it did, and on the
 * right how it went. The whole line opens and closes what is under it.
 */
export function RowHead({
  id,
  icon,
  title,
  hint = '',
  meta,
  isOpen,
  controls,
  onToggle,
  isExplained,
  isCompact,
}: {
  id?: string;
  /** A spinner while it runs, else the tool's picture. Left out in the tasks panel's rows. */
  icon?: ReactNode;
  title: ReactNode;
  /** What the title leaves out, told to a pointer that rests on the line. */
  hint?: string;
  meta?: ReactNode;
  isOpen: boolean;
  controls: string;
  onToggle: () => void;
  /** The line is an explanation: it wraps where the others cut short. */
  isExplained?: boolean;
  isCompact?: boolean;
}) {
  const told = useHint(() => hint);
  return (
    <button
      id={id}
      type="button"
      className={styles.head}
      data-explained={isExplained || undefined}
      data-compact={isCompact || undefined}
      data-open={isOpen || undefined}
      aria-expanded={isOpen}
      aria-controls={controls}
      {...told}
      onClick={onToggle}
    >
      {icon && <span className={styles.icon}>{icon}</span>}
      <span className={styles.title}>{title}</span>
      <ChevronRight {...ICON_SM} className={styles.chevron} />
      {meta && <span className={styles.meta}>{meta}</span>}
    </button>
  );
}
