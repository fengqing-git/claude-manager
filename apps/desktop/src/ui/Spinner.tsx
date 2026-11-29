import { classNames } from './classNames';
import styles from './Spinner.module.css';

export interface SpinnerProps {
  size?: 'small' | 'regular' | 'large';
  className?: string;
  /** Announced name; omit when nearby text already says what is happening. */
  label?: string;
}

/** An indeterminate activity indicator. */
export function Spinner({ size = 'regular', className, label }: SpinnerProps) {
  return (
    <svg
      className={classNames(styles.spinner, className)}
      data-size={size}
      viewBox="0 0 16 16"
      role={label ? 'img' : undefined}
      aria-label={label}
      aria-hidden={label ? undefined : true}
    >
      <circle className={styles.track} cx="8" cy="8" r="6.25" />
      <path className={styles.arc} d="M8 1.75a6.25 6.25 0 0 1 6.25 6.25" />
    </svg>
  );
}
