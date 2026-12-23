import { useEffect, useState } from 'react';

/** On as long as `isOn` is, and a moment longer: two calls close together read as one stretch. */
export function useLinger(isOn: boolean, milliseconds: number): boolean {
  const [isHeld, setHeld] = useState(isOn);
  useEffect(() => {
    if (isOn) {
      setHeld(true);
      return;
    }
    const timer = window.setTimeout(() => setHeld(false), milliseconds);
    return () => window.clearTimeout(timer);
  }, [isOn, milliseconds]);
  return isOn || isHeld;
}
