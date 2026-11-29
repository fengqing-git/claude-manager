import { Check } from 'lucide-react';
import type { ReactNode } from 'react';
import { ToggleButton, type ToggleButtonProps } from 'react-aria-components';
import styles from './Chip.module.css';
import { classNames } from './classNames';

export interface ChipProps {
  children: ReactNode;
  /** `command` uses a monospaced face, for `claude1` and other commands. */
  variant?: 'neutral' | 'command' | 'ok' | 'warn' | 'danger' | 'info';
  icon?: ReactNode;
  className?: string;
}

/** A small label: a command name, a state, a count. */
export function Chip({ children, variant = 'neutral', icon, className }: ChipProps) {
  return (
    <span className={classNames(styles.chip, className)} data-variant={variant}>
      {icon}
      {children}
    </span>
  );
}

export interface ToggleChipProps extends Omit<ToggleButtonProps, 'className' | 'children'> {
  children: ReactNode;
  /** Leading content such as an avatar; replaced by nothing when the chip is on. */
  leading?: ReactNode;
  className?: string;
}

/** A chip that can be switched on and off, such as an account's access to a folder. */
export function ToggleChip({ children, leading, className, ...props }: ToggleChipProps) {
  return (
    <ToggleButton {...props} className={classNames(styles.toggle, className)}>
      {({ isSelected }) => (
        <>
          {leading}
          <span className={styles.toggleLabel}>{children}</span>
          <span className={styles.mark} aria-hidden="true">
            {isSelected && <Check />}
          </span>
        </>
      )}
    </ToggleButton>
  );
}
