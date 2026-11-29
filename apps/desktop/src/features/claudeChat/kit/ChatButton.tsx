import type { ReactNode, Ref } from 'react';
import { Button, type ButtonProps } from 'react-aria-components';
import styles from './ChatButton.module.css';
import { ChatTooltip } from './ChatTooltip';

export interface ChatButtonProps extends Omit<ButtonProps, 'className'> {
  variant?: 'primary' | 'secondary' | 'ghost' | 'danger';
  /** `small` sits in a line of text: a notice, a row of the conversation. */
  size?: 'regular' | 'small';
  ref?: Ref<HTMLButtonElement>;
}

export function ChatButton({ variant = 'secondary', size = 'regular', ...props }: ChatButtonProps) {
  return (
    <Button
      {...props}
      className={styles.button}
      data-variant={variant}
      data-size={size === 'small' ? size : undefined}
    />
  );
}

export function ChatIconButton({
  label,
  keys,
  icon,
  hint,
  size = 'square',
  isMuted,
  ...props
}: Omit<ButtonProps, 'className' | 'children' | 'aria-label'> & {
  label: string;
  /** Said under the label in the tooltip, when the label alone isn't enough. */
  hint?: string;
  keys?: string;
  icon: ReactNode;
  size?: 'square' | 'small';
  isMuted?: boolean;
}) {
  return (
    <ChatTooltip content={label} description={hint} keys={keys}>
      <Button
        {...props}
        aria-label={label}
        className={styles.icon}
        data-size={size}
        data-muted={isMuted || undefined}
      >
        {icon}
      </Button>
    </ChatTooltip>
  );
}
