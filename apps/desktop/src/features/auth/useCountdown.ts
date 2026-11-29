import { useEffect, useState } from 'react';

/** Whole seconds left until `until` (milliseconds since the epoch); 0 once it has passed. */
export function useCountdown(until: number | null): number {
  const [, setTick] = useState(0);
  const remaining = until === null ? 0 : Math.max(0, Math.ceil((until - Date.now()) / 1000));
  useEffect(() => {
    if (until === null || until <= Date.now()) return;
    const timer = window.setInterval(() => {
      setTick((tick) => tick + 1);
      if (Date.now() >= until) window.clearInterval(timer);
    }, 250);
    return () => window.clearInterval(timer);
  }, [until]);
  return remaining;
}
