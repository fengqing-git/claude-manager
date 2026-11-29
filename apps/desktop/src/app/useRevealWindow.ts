import { useEffect } from 'react';
import { useHost } from '@/ipc/DaemonProvider';
import { usePreferences } from '@/ipc/queries';

/** Without a background service the window still appears, showing that it is connecting. */
const REVEAL_WITHOUT_CONTENT = 1200;
/** Lets the page settle after the first snapshot before the window appears. */
const SETTLE = 50;

/**
 * Tells the shell to show the window once real content is on the page, so it never opens
 * empty. A hidden window gets no animation frames, so this waits on timers, not paints.
 */
export function useRevealWindow(): void {
  const host = useHost();
  const hasContent = usePreferences().data !== undefined;
  useEffect(() => {
    const timer = window.setTimeout(
      () => host.ready(),
      hasContent ? SETTLE : REVEAL_WITHOUT_CONTENT,
    );
    return () => window.clearTimeout(timer);
  }, [host, hasContent]);
}
