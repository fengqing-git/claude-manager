import { useEffect, useState } from 'react';
import type { ChatPhase } from './chatModel';

/** Long enough for a plugin to say hello; a dialog that holds it up then shows in the terminal. */
const CURTAIN_MS = 4000;
/** A `claude` that starts in a worktree checks it out before its plugin can say hello. */
export const WORKTREE_CURTAIN_MS = 20_000;

/**
 * While a chat tab starts, covers the terminal so it doesn't flash before the chat appears. After
 * `holdMs` the terminal shows through, with whatever the CLI has to say.
 */
export function useChatCurtain(phase: ChatPhase | undefined, holdMs = CURTAIN_MS): boolean {
  const isStarting = phase === 'starting' || phase === 'waiting';
  const [hasExpired, setHasExpired] = useState(false);
  useEffect(() => {
    if (!isStarting) {
      setHasExpired(false);
      return;
    }
    const timer = window.setTimeout(() => setHasExpired(true), holdMs);
    return () => window.clearTimeout(timer);
  }, [isStarting, holdMs]);
  return isStarting && !hasExpired;
}
