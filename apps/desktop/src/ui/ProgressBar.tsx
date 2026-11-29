import type { ReactNode } from 'react';
import {
  ProgressBar as AriaProgressBar,
  type ProgressBarProps as AriaProgressBarProps,
  Label,
} from 'react-aria-components';
import { classNames } from './classNames';
import styles from './ProgressBar.module.css';

export interface ProgressBarProps extends Omit<AriaProgressBarProps, 'className' | 'children'> {
  label?: ReactNode;
  /** Shown at the end of the label row, such as "412 MB／1.1 GB · 約 2 分鐘". */
  detail?: ReactNode;
  tone?: 'accent' | 'ok';
  className?: string;
}

export function ProgressBar({
  label,
  detail,
  tone = 'accent',
  className,
  ...props
}: ProgressBarProps) {
  return (
    <AriaProgressBar {...props} className={classNames(styles.progress, className)} data-tone={tone}>
      {({ percentage, isIndeterminate }) => (
        <>
          {(label || detail) && (
            <div className={styles.labels}>
              {label && <Label className={styles.label}>{label}</Label>}
              {detail && <span className={styles.detail}>{detail}</span>}
            </div>
          )}
          <div className={styles.track}>
            <div
              className={styles.fill}
              data-indeterminate={isIndeterminate || undefined}
              style={isIndeterminate ? undefined : { width: `${percentage ?? 0}%` }}
            />
          </div>
        </>
      )}
    </AriaProgressBar>
  );
}
