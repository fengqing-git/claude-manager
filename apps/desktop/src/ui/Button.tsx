import type { ReactNode, Ref } from 'react';
import { Button as AriaButton, type ButtonProps as AriaButtonProps } from 'react-aria-components';
import styles from './Button.module.css';
import { classNames } from './classNames';
import { Spinner } from './Spinner';

export type ButtonVariant = 'primary' | 'secondary' | 'plain' | 'destructive';
export type ButtonSize = 'small' | 'regular' | 'large';

export interface ButtonProps extends Omit<AriaButtonProps, 'className' | 'children'> {
  variant?: ButtonVariant;
  size?: ButtonSize;
  /** Shown before the label; replaced by a spinner while pending. */
  icon?: ReactNode;
  /** Red text on a quiet button, for actions that remove things without shouting. */
  tone?: 'neutral' | 'danger';
  className?: string;
  children?: ReactNode;
  /** The button element, for moving focus to it after the view around it changes. */
  ref?: Ref<HTMLButtonElement>;
}

/** A capsule push button. Buttons are verbs: 「停止」, 「共用資料夾…」. */
export function Button({
  variant = 'secondary',
  size = 'regular',
  icon,
  tone = 'neutral',
  className,
  children,
  ...props
}: ButtonProps) {
  return (
    <AriaButton
      {...props}
      className={classNames(styles.button, className)}
      data-variant={variant}
      data-size={size}
      data-tone={tone === 'danger' ? tone : undefined}
      data-icon-only={children ? undefined : true}
    >
      {({ isPending }) => (
        <>
          {isPending ? <Spinner size="small" /> : icon}
          {children !== undefined && <span className={styles.label}>{children}</span>}
        </>
      )}
    </AriaButton>
  );
}
