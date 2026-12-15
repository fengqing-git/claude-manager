import { useEffect } from 'react';

/**
 * Asks the store again whenever the person comes back to the window, while `isActive`. React
 * Query's own focus check only sees `visibilitychange`, which switching windows in Tauri doesn't
 * fire.
 */
export function useRefetchOnFocus(
  refetch: (options: { cancelRefetch: boolean }) => Promise<unknown>,
  isActive = true,
): void {
  useEffect(() => {
    if (!isActive) return;
    const look = () => {
      if (document.visibilityState !== 'hidden') void refetch({ cancelRefetch: false });
    };
    window.addEventListener('focus', look);
    document.addEventListener('visibilitychange', look);
    return () => {
      window.removeEventListener('focus', look);
      document.removeEventListener('visibilitychange', look);
    };
  }, [refetch, isActive]);
}
