import { useLayoutEffect, useRef } from 'react';

/** For this long after a button changes, a press may still be meant for what was there before. */
const SETTLE_MS = 600;

/** Whether a press at `at` came late enough to be meant for what is there since `since`. */
export function isSettled(since: number, at = performance.now()): boolean {
  return at - since >= SETTLE_MS;
}

/**
 * For a button that turns into the one that undoes it, as 「更新」 into the ring that stops the
 * update: the second of two quick presses does nothing. `isOn` says which of the two it is now;
 * one that is on from the start counts as just turned. A press counts from when it goes down.
 */
export function useSettledPress(isOn: boolean, onPress: (() => void) | undefined) {
  const wasOn = useRef(false);
  const since = useRef(Number.NEGATIVE_INFINITY);
  const pressedAt = useRef(0);
  useLayoutEffect(() => {
    if (isOn === wasOn.current) return;
    wasOn.current = isOn;
    since.current = performance.now();
  }, [isOn]);
  return {
    onPressStart: () => {
      pressedAt.current = performance.now();
    },
    onPress: () => {
      if (isSettled(since.current, pressedAt.current)) onPress?.();
    },
  };
}
