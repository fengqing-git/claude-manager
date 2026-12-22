import { useEffect, useRef, useState } from 'react';
import { useDialogOpen } from '@/features/claudeChat/kit/useDialogOpen';
import type { ApiError, ClaudeEngine } from '@/ipc/types';

/** The reason of a sign-in made somewhere else. */
export const FREED = 'freed';

/** Long enough to read that it went well. */
const DONE_MS = 900;

/**
 * How a conversation that waited for a sign-in goes on: by itself, once for each `reason` that it
 * can now. A dialog that comes up then is the tab asking first, as where Claude Desktop has the
 * conversation open too; left at that, going on is the person's to press.
 */
export function useGoingOn({
  reason,
  engine,
  error,
  start,
}: {
  /** The sign-in that made it possible; null while it is not. */
  reason: string | null;
  /** What it works with then. */
  engine: ClaudeEngine;
  /** What the last start was refused with. */
  error: ApiError;
  start: (engine: ClaudeEngine) => void;
}) {
  /** The refusal it went on after: until the tab answers with another one, or asks. */
  const [wentAfter, setWentAfter] = useState<ApiError | null>(null);
  const [wasAsked, setWasAsked] = useState(false);
  const isDialogOpen = useDialogOpen();
  if (wentAfter && isDialogOpen) {
    setWentAfter(null);
    setWasAsked(true);
  }

  const taken = useRef<string | null>(null);
  const goOn = (chosen: ClaudeEngine) => {
    setWentAfter(error);
    start(chosen);
  };
  const latest = useRef({ engine, goOn });
  latest.current = { engine, goOn };
  useEffect(() => {
    if (reason === null || taken.current === reason) return;
    const timer = setTimeout(() => {
      taken.current = reason;
      latest.current.goOn(latest.current.engine);
    }, DONE_MS);
    return () => clearTimeout(timer);
  }, [reason]);

  return {
    /** The tab asked, and is still here. */
    wasAsked,
    /** It was told to go on, and has not answered yet. */
    isGoing: wentAfter === error,
    goOn: () => goOn(engine),
    /** Goes on with `chosen`, which may work at once: that is no reason to go on once more. */
    goOnWith: (chosen: ClaudeEngine) => {
      taken.current = FREED;
      goOn(chosen);
    },
  };
}
