import { useEffect, useState } from 'react';

/** How long something may load before the page says it is loading. */
export const QUIET_LOADING_MS = 300;

/** True once `isOn` has held for `ms`; a short wait shows nothing at all. */
export function useAfter(isOn: boolean, ms: number = QUIET_LOADING_MS): boolean {
  const [isLate, setIsLate] = useState(false);
  useEffect(() => {
    if (!isOn) {
      setIsLate(false);
      return;
    }
    const timer = window.setTimeout(() => setIsLate(true), ms);
    return () => window.clearTimeout(timer);
  }, [isOn, ms]);
  return isOn && isLate;
}
