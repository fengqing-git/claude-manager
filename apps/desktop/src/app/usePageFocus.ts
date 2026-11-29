import { useRouterState } from '@tanstack/react-router';
import { useEffect, useRef } from 'react';

/**
 * Moves focus to the page title after navigation so screen readers announce the new
 * page. Pages that place focus themselves (the terminal) mark an element with
 * `data-focus-managed`.
 */
export function usePageFocus(): void {
  const pathname = useRouterState({ select: (state) => state.location.pathname });
  const previous = useRef(pathname);
  useEffect(() => {
    if (previous.current === pathname) return;
    previous.current = pathname;
    const frame = requestAnimationFrame(() => {
      const main = document.getElementById('main');
      if (!main || main.querySelector('[data-focus-managed]')) return;
      main.querySelector<HTMLElement>('h1[data-page-title]')?.focus({ preventScroll: true });
    });
    return () => cancelAnimationFrame(frame);
  }, [pathname]);
}
