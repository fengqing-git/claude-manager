import type { ReactNode } from 'react';
import {
  Popover as AriaPopover,
  type PopoverProps as AriaPopoverProps,
  Dialog,
} from 'react-aria-components';
import { classNames } from './classNames';
import styles from './Popover.module.css';

export interface PopoverProps extends Omit<AriaPopoverProps, 'children' | 'className'> {
  /** Names the popover for assistive technology. */
  'aria-label'?: string;
  className?: string;
  children: ReactNode;
}

/** A floating panel with its own focus scope, opened from a trigger. */
export function Popover({ children, className, 'aria-label': label, ...props }: PopoverProps) {
  return (
    <AriaPopover offset={8} {...props} className={classNames(styles.popover, className)}>
      <Dialog className={styles.dialog} aria-label={label}>
        {children}
      </Dialog>
    </AriaPopover>
  );
}

/** Popover chrome without a dialog, for menus and list boxes. */
export function PopoverSurface({
  children,
  className,
  ...props
}: Omit<AriaPopoverProps, 'className'> & { className?: string }) {
  return (
    <AriaPopover offset={6} {...props} className={classNames(styles.popover, className)}>
      {children}
    </AriaPopover>
  );
}
