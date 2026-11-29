import { useEffect } from 'react';
import { useHost } from '@/ipc/DaemonProvider';

/**
 * While `isOn`, the window stays out of screenshots, recordings and screen sharing: the QR code
 * on it lets whoever sees it ask to pair. It is shared again as soon as the code goes.
 */
export function useCaptureProtection(isOn: boolean): void {
  const host = useHost();
  useEffect(() => {
    if (!isOn) return;
    // Best effort: a window the system can't protect still shows the code.
    void host.setCaptureProtected(true).catch(() => {});
    return () => {
      void host.setCaptureProtected(false).catch(() => {});
    };
  }, [host, isOn]);
}
