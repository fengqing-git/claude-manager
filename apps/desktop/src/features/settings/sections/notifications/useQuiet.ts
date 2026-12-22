import { useQueryClient } from '@tanstack/react-query';
import { useCallback, useSyncExternalStore } from 'react';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { useDaemonMutation } from '@/ipc/mutations';
import { queryKeys } from '@/ipc/queryKeys';
import { subscribePageSight } from '@/lib/pageVisibility';

/** The most `setTimeout` can wait; anything longer fires at once. */
const LONGEST_WAIT_MS = 2 ** 31 - 1;

/** When the background service's `morning` begins, by this computer's clock. */
const MORNING_HOUR = 8;

/**
 * Calls `onPassed` once `time` is past. A single timer waits for it; timers stand still while
 * the computer sleeps, so the window coming back into sight looks again.
 */
function watchTime(time: number, onPassed: () => void): () => void {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const look = () => {
    clearTimeout(timer);
    const left = time - Date.now();
    if (left > 0) timer = setTimeout(look, Math.min(left, LONGEST_WAIT_MS));
    else onPassed();
  };
  look();
  const stopLooking = subscribePageSight(look);
  return () => {
    clearTimeout(timer);
    stopLooking();
  };
}

/** When quiet time ends, in milliseconds; null without one, and by itself once it is over. */
export function useQuietEnd(quietUntil: string | null): number | null {
  const end = quietUntil === null ? 0 : Date.parse(quietUntil);
  const subscribe = useCallback(
    (onChange: () => void) => (end > Date.now() ? watchTime(end, onChange) : () => {}),
    [end],
  );
  const isQuiet = useSyncExternalStore(subscribe, () => end > Date.now());
  return isQuiet ? end : null;
}

/** Whether the next morning is still today's, as it is after midnight. */
export function useIsBeforeMorning(): boolean {
  return useSyncExternalStore(subscribePageSight, () => new Date().getHours() < MORNING_HOUR);
}

/** Starts quiet time, or ends it without `until`; the answer replaces the cached preferences. */
export function useSetQuiet() {
  const queries = useQueryClient();
  const showError = useErrorToast();
  return useDaemonMutation('deskNotice.setQuiet', {
    onSuccess: (preferences) => {
      queries.setQueryData(queryKeys.preferences, preferences);
    },
    onError: (error) => showError(error),
  });
}
