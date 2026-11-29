import { type RefObject, useEffect } from 'react';
import { useChatStore } from './chatStore';
import { isShown } from './kit/isShown';
import { markSeen } from './tabActivity';

/**
 * Clears a tab's "finished, not seen yet" once its content is in front of the person: on screen,
 * in a window that has the focus, whether it shows the chat or the terminal. Only the selected
 * tab of the account on screen has its content drawn at all.
 */
export function useMarkSeen(tabId: string, content: RefObject<HTMLElement | null>): void {
  const hasUnseenEnd = useChatStore((state) => state.chats[tabId]?.hasUnseenEnd === true);
  useEffect(() => {
    if (!hasUnseenEnd) return;
    const check = () => {
      if (document.visibilityState === 'hidden' || !document.hasFocus()) return;
      if (isShown(content.current)) markSeen(tabId);
    };
    check();
    window.addEventListener('focus', check);
    document.addEventListener('visibilitychange', check);
    const element = content.current;
    const observer =
      element && typeof IntersectionObserver !== 'undefined'
        ? new IntersectionObserver((entries) => {
            if (entries.some((entry) => entry.isIntersecting)) check();
          })
        : null;
    if (element) observer?.observe(element);
    return () => {
      window.removeEventListener('focus', check);
      document.removeEventListener('visibilitychange', check);
      observer?.disconnect();
    };
  }, [tabId, hasUnseenEnd, content]);
}
