import { useEffect, useState } from 'react';

/** True once `isOn` has held for `delayMs`, so what is over quickly never flashes. */
export function useHeldFor(isOn: boolean, delayMs: number): boolean {
  const [isHeld, setIsHeld] = useState(false);
  useEffect(() => {
    setIsHeld(false);
    if (!isOn) return;
    const timer = window.setTimeout(() => setIsHeld(true), delayMs);
    return () => window.clearTimeout(timer);
  }, [isOn, delayMs]);
  return isOn && isHeld;
}
