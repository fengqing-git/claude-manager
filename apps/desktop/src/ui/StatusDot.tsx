import { classNames } from './classNames';
import styles from './StatusDot.module.css';

export type StatusTone = 'ok' | 'warn' | 'off' | 'danger';

export interface StatusDotProps {
  tone: StatusTone;
  size?: 'small' | 'regular';
  className?: string;
}

/** A small colored dot. Always pair it with text: color alone never carries status. */
export function StatusDot({ tone, size = 'regular', className }: StatusDotProps) {
  return (
    <span
      className={classNames(styles.dot, className)}
      data-tone={tone}
      data-size={size}
      aria-hidden="true"
    />
  );
}
