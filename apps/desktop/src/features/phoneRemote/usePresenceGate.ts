import { useCallback, useEffect, useRef, useState } from 'react';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { toApiError } from '@/ipc/errors';
import { type PresenceState, presenceProblem } from './presence';

/**
 * A change the daemon makes only once the system verified the person. While it waits, and when
 * the verification let nothing through, `state` says so for a note under the control that
 * asked; any other refusal is a toast. One at a time: asking again while waiting does nothing.
 * `isOn`: what the change turns on is on by now, from here or elsewhere, so no problem is left.
 */
export function usePresenceGate(isOn = false) {
  const showError = useErrorToast();
  const [state, setState] = useState<PresenceState | null>(null);
  const isAsking = useRef(false);

  useEffect(() => {
    if (isOn) setState((current) => (current?.kind === 'waiting' ? current : null));
  }, [isOn]);

  /** Resolves with the daemon's answer, or `undefined` when nothing changed. */
  const run = useCallback(
    async <T>(change: () => Promise<T>): Promise<T | undefined> => {
      if (isAsking.current) return undefined;
      isAsking.current = true;
      setState({ kind: 'waiting' });
      try {
        const answer = await change();
        setState(null);
        return answer;
      } catch (error) {
        const problem = presenceProblem(toApiError(error));
        setState(problem);
        if (!problem) showError(error);
        return undefined;
      } finally {
        isAsking.current = false;
      }
    },
    [showError],
  );

  const clear = useCallback(() => setState(null), []);

  return { state, isWaiting: state?.kind === 'waiting', run, clear };
}
