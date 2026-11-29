import { type ReactElement, type ReactNode, useState } from 'react';
import type { TooltipProps } from '@/ui/Tooltip';
import { Tooltip } from '@/ui/Tooltip';

/** Whether `element`'s words run past its box: cut off with an ellipsis or a line clamp. */
export function isCut(element: Element | null | undefined): boolean {
  if (!element) return false;
  return (
    element.scrollWidth > element.clientWidth + 1 || element.scrollHeight > element.clientHeight + 1
  );
}

/**
 * The whole of words a narrow place cuts short, on hover or focus of `children` (a React Aria
 * element), and only when `isShort()` says they are cut: words that fit get no tooltip.
 */
export function CutTip({
  content,
  isShort,
  placement = 'top',
  children,
}: {
  content: ReactNode;
  isShort: () => boolean;
  placement?: TooltipProps['placement'];
  children: ReactElement;
}) {
  const [isOpen, setOpen] = useState(false);
  return (
    <Tooltip
      content={content}
      placement={placement}
      isOpen={isOpen}
      onOpenChange={(open) => setOpen(open && isShort())}
    >
      {children}
    </Tooltip>
  );
}
