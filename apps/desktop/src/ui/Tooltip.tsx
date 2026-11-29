import type { ReactElement, ReactNode, RefObject } from 'react';
import {
  Tooltip as AriaTooltip,
  type TooltipProps as AriaTooltipProps,
  TooltipTrigger,
} from 'react-aria-components';
import { KeyHint } from './KeyHint';
import styles from './Tooltip.module.css';

export interface TooltipProps {
  content: ReactNode;
  shortcut?: string;
  placement?: AriaTooltipProps['placement'];
  /** A focusable React Aria element, such as a Button. */
  children: ReactElement;
  isDisabled?: boolean;
  /** Controls when it shows, such as to confirm what a button just did. */
  isOpen?: boolean;
  onOpenChange?: (isOpen: boolean) => void;
  /** Points at part of the trigger instead, such as a label at the end of a row. */
  triggerRef?: RefObject<Element | null>;
}

export function Tooltip({
  content,
  shortcut,
  placement = 'bottom',
  children,
  isDisabled,
  isOpen,
  onOpenChange,
  triggerRef,
}: TooltipProps) {
  return (
    <TooltipTrigger
      delay={650}
      closeDelay={120}
      isDisabled={isDisabled}
      isOpen={isOpen}
      onOpenChange={onOpenChange}
    >
      {children}
      {/* Turned off while showing, it goes at once rather than staying with nothing to say. */}
      {!isDisabled && (
        <AriaTooltip
          className={styles.tooltip}
          placement={placement}
          offset={7}
          triggerRef={triggerRef}
        >
          <span>{content}</span>
          {shortcut && <KeyHint keys={shortcut} className={styles.shortcut} />}
        </AriaTooltip>
      )}
    </TooltipTrigger>
  );
}
