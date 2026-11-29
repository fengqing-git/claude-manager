import { useCallback, useEffect, useRef, useState } from 'react';

/** How long the button stays Send after a send: the second click of a double click lands here. */
export const SEND_HOLD_MS = 900;

/**
 * Keeps the message box's button from turning into Stop while a send is under way and for a
 * moment after it, so a second click meant for Send never stops the turn.
 */
export function useSendHold(): {
  isHolding: boolean;
  hold: <T>(sending: Promise<T>) => Promise<T>;
} {
  const [isHolding, setIsHolding] = useState(false);
  const timer = useRef<number | undefined>(undefined);
  const pending = useRef(0);
  useEffect(() => () => window.clearTimeout(timer.current), []);
  const hold = useCallback(<T>(sending: Promise<T>): Promise<T> => {
    window.clearTimeout(timer.current);
    pending.current += 1;
    setIsHolding(true);
    return sending.finally(() => {
      pending.current -= 1;
      if (pending.current > 0) return;
      window.clearTimeout(timer.current);
      timer.current = window.setTimeout(() => setIsHolding(false), SEND_HOLD_MS);
    });
  }, []);
  return { isHolding, hold };
}
