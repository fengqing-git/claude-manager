import type { ReactNode } from 'react';
import { Switch as AriaSwitch, type SwitchProps as AriaSwitchProps } from 'react-aria-components';
import { classNames } from './classNames';
import styles from './Switch.module.css';

export interface SwitchProps extends Omit<AriaSwitchProps, 'className' | 'children'> {
  /** Visible label; give `aria-label` or `aria-labelledby` instead when a row labels it. */
  children?: ReactNode;
  className?: string;
}

/** An on/off switch for settings that apply right away. */
export function Switch({ children, className, ...props }: SwitchProps) {
  return (
    <AriaSwitch {...props} className={classNames(styles.switch, className)}>
      {children && <span className={styles.label}>{children}</span>}
      <span className={styles.track} aria-hidden="true">
        <span className={styles.knob} />
      </span>
    </AriaSwitch>
  );
}
