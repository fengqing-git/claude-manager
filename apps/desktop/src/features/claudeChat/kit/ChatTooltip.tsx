import type { ReactElement, ReactNode } from 'react';
import { Tooltip, type TooltipProps, TooltipTrigger } from 'react-aria-components';
import styles from './ChatTooltip.module.css';

export function ChatTooltip({
  content,
  description,
  keys,
  placement = 'top',
  isDisabled,
  children,
}: {
  content: ReactNode;
  /** A sentence under the name, for an action whose name alone doesn't say what it does. */
  description?: string;
  keys?: string;
  placement?: TooltipProps['placement'];
  isDisabled?: boolean;
  /** A focusable React Aria element, such as a Button. */
  children: ReactElement;
}) {
  return (
    <TooltipTrigger delay={450} closeDelay={80} isDisabled={isDisabled}>
      {children}
      <Tooltip
        className={styles.tooltip}
        data-described={description ? true : undefined}
        placement={placement}
        offset={6}
      >
        <span className={styles.name}>{content}</span>
        {keys && <kbd className={styles.keys}>{keys}</kbd>}
        {description && <span className={styles.description}>{description}</span>}
      </Tooltip>
    </TooltipTrigger>
  );
}
