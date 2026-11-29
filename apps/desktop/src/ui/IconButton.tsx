import type { ReactNode } from 'react';
import { Button, type ButtonProps } from './Button';
import { Tooltip } from './Tooltip';

export interface IconButtonProps extends Omit<ButtonProps, 'children' | 'icon' | 'aria-label'> {
  /** Accessible name, also shown as the tooltip. */
  label: string;
  icon: ReactNode;
  /** Display form of the keyboard shortcut, shown in the tooltip. */
  shortcut?: string;
  tooltipPlacement?: 'top' | 'bottom' | 'start' | 'end';
  /** Shows the tooltip on demand, such as 「已複製」 right after copying. */
  tooltip?: { isOpen: boolean; onOpenChange: (isOpen: boolean) => void };
}

/** A square button that shows only an icon; its name appears as a tooltip. */
export function IconButton({
  label,
  icon,
  shortcut,
  variant = 'plain',
  tooltipPlacement,
  tooltip,
  ...props
}: IconButtonProps) {
  return (
    <Tooltip
      content={label}
      shortcut={shortcut}
      placement={tooltipPlacement}
      isOpen={tooltip?.isOpen}
      onOpenChange={tooltip?.onOpenChange}
    >
      <Button {...props} variant={variant} icon={icon} aria-label={label} />
    </Tooltip>
  );
}
