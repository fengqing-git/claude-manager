import { type RefObject, useEffect, useState } from 'react';
import { CONVERSATION_WIDTHS, setUiPreferences, useUiPreferences } from '@/app/uiPreferences';
import type { EdgeSize } from '@/ui/edgeSize';

/** Narrower than this, the card has no room for the list beside a conversation: it floats. */
export const OVERLAY_BELOW = 640;

export interface ConversationPanel {
  /** The list's size as it shows now, including a drag in progress. */
  size: EdgeSize;
  isResizing: boolean;
  /** The card is too narrow: the list floats over the conversation while it is open. */
  isOverlay: boolean;
  isShown: boolean;
  toggle(): void;
  /** Closes the floating list; beside the conversation it stays as the person left it. */
  dismiss(): void;
  preview(size: EdgeSize | null): void;
  change(size: EdgeSize, width: number | null): void;
}

function useIsNarrowerThan(element: RefObject<Element | null>, width: number): boolean {
  const [isNarrow, setIsNarrow] = useState(false);
  useEffect(() => {
    const target = element.current;
    if (!target) return;
    // Nothing laid out yet (or no layout at all, as in tests) is not narrow.
    const check = () => setIsNarrow(target.clientWidth > 0 && target.clientWidth < width);
    check();
    if (typeof ResizeObserver === 'undefined') return;
    const observer = new ResizeObserver(check);
    observer.observe(target);
    return () => observer.disconnect();
  }, [element, width]);
  return isNarrow;
}

/**
 * The conversation list beside an account's conversation. Its width and whether it is hidden are
 * remembered for every account; in a narrow card it is opened over the conversation instead.
 */
export function useConversationPanel(card: RefObject<HTMLElement | null>): ConversationPanel {
  const preferences = useUiPreferences();
  const isOverlay = useIsNarrowerThan(card, OVERLAY_BELOW);
  const [preview, setPreview] = useState<EdgeSize | null>(null);
  const [isFloating, setIsFloating] = useState(false);
  if (!isOverlay && isFloating) setIsFloating(false);
  const stored: EdgeSize = {
    width: preferences.conversationsWidth ?? CONVERSATION_WIDTHS.default,
    collapsed: preferences.conversationsCollapsed,
  };
  return {
    size: preview ?? stored,
    isResizing: preview !== null,
    isOverlay,
    isShown: isOverlay ? isFloating : !stored.collapsed,
    toggle: () => {
      if (isOverlay) setIsFloating((open) => !open);
      else setUiPreferences({ conversationsCollapsed: !stored.collapsed });
    },
    dismiss: () => setIsFloating(false),
    preview: setPreview,
    change: (size, width) =>
      setUiPreferences({
        conversationsCollapsed: size.collapsed,
        ...(width === null || !size.collapsed ? { conversationsWidth: width } : {}),
      }),
  };
}
