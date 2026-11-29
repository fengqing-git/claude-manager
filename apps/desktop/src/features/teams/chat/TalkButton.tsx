import type { ReactNode } from 'react';
import { Button, type ButtonProps } from 'react-aria-components';
import { classNames } from '@/ui/classNames';
import { Spinner } from '@/ui/Spinner';
import styles from './TalkButton.module.css';

/**
 * The 對話 mode's buttons (v3): a card-like push button, the accent for the one that moves things
 * on, and a link for a quiet word in a line of text.
 */
export function TalkButton({
  variant = 'card',
  size = 'regular',
  icon,
  className,
  children,
  ...props
}: Omit<ButtonProps, 'className' | 'children'> & {
  variant?: 'card' | 'primary' | 'link';
  size?: 'small' | 'regular';
  icon?: ReactNode;
  className?: string;
  children: ReactNode;
}) {
  return (
    <Button
      {...props}
      className={classNames(styles.button, className)}
      data-variant={variant}
      data-size={size}
    >
      {({ isPending }) => (
        <>
          {isPending ? <Spinner size="small" /> : icon}
          {children}
        </>
      )}
    </Button>
  );
}
