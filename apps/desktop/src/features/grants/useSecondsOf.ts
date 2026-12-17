import { useEffect, useState } from 'react';

/**
 * The time now, again each time a whole number of seconds lies between it and `moment`: a clock
 * counting from it, or down to it, changes exactly when its seconds do.
 */
export function useSecondsOf(moment: number): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    let timer: number;
    const wait = () => {
      const past = (((Date.now() - moment) % 1000) + 1000) % 1000;
      timer = window.setTimeout(() => {
        setNow(Date.now());
        wait();
      }, 1000 - past);
    };
    wait();
    return () => window.clearTimeout(timer);
  }, [moment]);
  return now;
}
