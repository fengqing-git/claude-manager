import { useCallback, useEffect, useRef, useState } from 'react';
import { useDaemon } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import type { ApiError, PluginGrant } from '@/ipc/types';
import { useCallPerson } from './useCallPerson';

/** A question that appears under someone's hands takes no answer from what they were typing. */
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
    const settle = () => {
      seenSince.current = performance.now();
    };
    settle();
    callPerson().then(settle, () => {});
    document.addEventListener('visibilitychange', settle);
    return () => document.removeEventListener('visibilitychange', settle);
  }, [callPerson]);

  useEffect(() => {
    if (!isOpen || isAllowing) return;
    const timer = setTimeout(refuse, Math.max(0, until - Date.now()) + GRACE_MS);
    return () => clearTimeout(timer);
  }, [isOpen, isAllowing, until, refuse]);

  const isSettled = (at: number) => at - seenSince.current >= SETTLE_MS;
  return {
    isAllowing,
    error,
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
