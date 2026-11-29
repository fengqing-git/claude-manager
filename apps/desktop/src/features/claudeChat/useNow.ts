import { useEffect, useState } from 'react';
import { usePageSeen } from '@/lib/pageVisibility';

/**
 * The current time, refreshed every interval while `isActive` and the page is in front: the clocks
 * of a window that is hidden or behind another wait, and read the time afresh when it comes back.
 */
export function useNow(isActive: boolean, intervalMs = 1000): number {
  const [now, setNow] = useState(() => Date.now());
  const isTicking = usePageSeen() && isActive;
  useEffect(() => {
    if (!isTicking) return;
    setNow(Date.now());
    const timer = window.setInterval(() => setNow(Date.now()), intervalMs);
    return () => window.clearInterval(timer);
  }, [isTicking, intervalMs]);
  return now;
}
