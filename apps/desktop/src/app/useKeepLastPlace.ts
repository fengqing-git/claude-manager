import { useRouterState } from '@tanstack/react-router';
import { useEffect } from 'react';
import { useLinkedWindow } from '@/features/linkedWindow/linkedWindow';
import { type TerminalTab, useTerminalStore } from '@/features/terminal/terminalStore';
import { useInstances } from '@/ipc/queries';
import { dropOpeningPlace, keepLastPlace, settleLastPlace } from './lastPlace';

/** The slot of the account whose page this is; null on any other page. */
function slotOf(pathname: string): number | null {
  const slot = /^\/accounts\/(\d+)\/?$/.exec(pathname)?.[1];
  return slot === undefined ? null : Number(slot);
}

/** A new conversation nothing was said in does not come back; its account is all to go back to. */
const comesBack = (tab: TerminalTab) => tab.kind !== 'claude' || tab.resume !== undefined;

/**
 * Keeps where the person is for the next start of the app: the account whose page this is and its
 * tab on screen, once they have stood a while. Not in a linked window, which shows another
 * computer.
 */
export function useKeepLastPlace(): void {
  const isLinked = useLinkedWindow() !== null;
  const pathname = useRouterState({ select: (state) => state.location.pathname });
  const slot = slotOf(pathname);
  const { data: instances } = useInstances();
  const account = instances?.find(({ instance }) => instance.slot === slot)?.instance.id ?? null;
  const tab = useTerminalStore((state) => {
    if (slot === null) return null;
    const shown = state.tabs[state.active[slot] ?? state.order[slot]?.[0] ?? ''];
    return shown && comesBack(shown) ? shown.id : null;
  });
  const isKnown = !isLinked && instances !== undefined;
  useEffect(() => {
    // On the way to a place it is `ReturnPage` that keeps it, before anything of it is drawn.
    if (!isKnown || pathname === '/') return;
    // The first-run steps come before that place, which stays what it was.
    if (pathname === '/welcome') settleLastPlace();
    else keepLastPlace(account === null ? null : { account, tab });
  }, [isKnown, pathname, account, tab]);
  // A page loaded again on purpose says goodbye; one that died does not.
  useEffect(() => {
    window.addEventListener('pagehide', settleLastPlace);
    return () => {
      window.removeEventListener('pagehide', settleLastPlace);
      dropOpeningPlace();
    };
  }, []);
}
