import { useCallback, useEffect, useRef, useState } from 'react';
import { useDaemon } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import type { ApiError, PluginGrant } from '@/ipc/types';
import { isPageInactive, subscribePageSight } from '@/lib/pageVisibility';
import { useCallPerson } from './useCallPerson';

/**
 * How long a question takes no answer once it appears or its window comes back: whoever is there
 * may still be typing, or have clicked only to bring the window to the front.
 */
const SETTLE_MS = 500;
/** The background service says no itself once the time is up; this much later, the app does. */
const GRACE_MS = 1_000;

/**
 * The person's answer to a plugin's request. A no stands at once, wherever it comes from: the
 * button, Esc, the time running out. A yes waits for the background service; `onAnswered` is
 * called when there is nothing left to ask.
 */
export function useGrantAnswer(grant: PluginGrant, isOpen: boolean, onAnswered: () => void) {
  const client = useDaemon();
  const callPerson = useCallPerson();
  const [isAllowing, setAllowing] = useState(false);
  const [error, setError] = useState<ApiError | null>(null);
  const [isSettling, setSettling] = useState(true);
  const seenSince = useRef(Number.POSITIVE_INFINITY);
  const pressedAt = useRef(Number.NEGATIVE_INFINITY);
  const answered = useRef(onAnswered);
  answered.current = onAnswered;
  const { id } = grant;
  const until = Date.parse(grant.until);

  const send = useCallback(
    (allow: boolean) => client.call('plugin.grantAnswer', { grant: id, allow }),
    [client, id],
  );
  const refuse = useCallback(() => {
    answered.current();
    // Unheard, it is refused all the same once its time is up.
    send(false).catch(() => {});
  }, [send]);

  useEffect(() => {
    if (!isOpen) return;
    let isGone = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const settle = () => {
      if (isGone) return;
      seenSince.current = performance.now();
      setSettling(true);
      clearTimeout(timer);
      // In the back it stays so: a press there first brings the window to the front.
      if (!isPageInactive()) timer = setTimeout(() => setSettling(false), SETTLE_MS);
    };
    settle();
    callPerson().then(settle, () => {});
    const stopWatching = subscribePageSight(settle);
    return () => {
      isGone = true;
      clearTimeout(timer);
      stopWatching();
    };
  }, [isOpen, callPerson]);

  useEffect(() => {
    if (!isOpen || isAllowing) return;
    const timer = setTimeout(refuse, Math.max(0, until - Date.now()) + GRACE_MS);
    return () => clearTimeout(timer);
  }, [isOpen, isAllowing, until, refuse]);

  const isSettled = (at: number) => at - seenSince.current >= SETTLE_MS;
  return {
    isAllowing,
    error,
    /** The buttons take no press yet, which they have to look like. */
    isSettling,
    /** A button goes down: that moment counts, however late it is let go. */
    press: () => {
      pressedAt.current = performance.now();
    },
    deny: () => {
      if (isSettled(pressedAt.current)) refuse();
    },
    /** Esc. */
    leave: () => {
      if (isSettled(performance.now())) refuse();
    },
    allow: () => {
      if (!isSettled(pressedAt.current) || isAllowing) return;
      setError(null);
      setAllowing(true);
      send(true).then(
        () => answered.current(),
        (failure: unknown) => {
          const problem = toApiError(failure);
          // Over meanwhile: withdrawn, or its time was up.
          if (problem.code === 'not_found') return answered.current();
          setError(problem);
          setAllowing(false);
        },
      );
    },
  };
}
