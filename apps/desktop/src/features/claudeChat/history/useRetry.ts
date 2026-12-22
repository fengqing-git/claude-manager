import { useEffect, useState } from 'react';
import { useHeldFor } from '../kit/useHeldFor';

/** A try that fails at once still shows that it was made. */
const TRY_SHOWN_MS = 600;
/** One the app makes by itself shows only once it takes a while. */
const SLOW_MS = 400;

/** The person's way to ask once more for what did not come, and how that shows. */
export function useRetry(isLoading: boolean, onRetry: () => void) {
  const isSlow = useHeldFor(isLoading, SLOW_MS);
  const [isTrying, setIsTrying] = useState(false);
  useEffect(() => {
    if (!isTrying) return;
    const timer = window.setTimeout(() => setIsTrying(false), TRY_SHOWN_MS);
    return () => window.clearTimeout(timer);
  }, [isTrying]);
  const retry = () => {
    setIsTrying(true);
    onRetry();
  };
  return { isSlow, isPending: isTrying || isSlow, retry };
}
