import { useCallback, useMemo, useRef, useState, useSyncExternalStore } from 'react';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { useHost } from '@/ipc/DaemonProvider';
import { type DesktopStatus, desktopAppFor } from '@/ipc/desktopApp';
import type { InstanceId } from '@/ipc/types';
import { desktopStatusesOf } from './desktopStatuses';
import { desktopIsPreparing } from './desktopText';
import { openDesktop } from './openDesktop';

/** The account's Claude Desktop: what it is doing, and opening it. */
export function useAccountDesktop(instance: InstanceId) {
  const host = useHost();
  const showError = useErrorToast();
  const bridge = desktopAppFor(host);
  const store = desktopStatusesOf(bridge);
  const status = useSyncExternalStore(store.subscribe, () => store.get(instance));
  // From the press until the shell says anything new: the status it had then.
  const [pressed, setPressed] = useState<{ status: DesktopStatus | null } | null>(null);
  const inFlight = useRef(0);
  const busy = (pressed !== null && pressed.status === status) || desktopIsPreparing(status);

  const open = useCallback(async () => {
    const before = store.get(instance);
    if (desktopIsPreparing(before)) return;
    // Pressing again while it runs only brings its windows forward.
    const isRunning = before?.phase === 'running';
    if (inFlight.current > 0 && !isRunning) return;
    inFlight.current += 1;
    if (!isRunning) {
      store.forgetFailure(instance);
      setPressed({ status: store.get(instance) });
    }
    try {
      await openDesktop(bridge, store, instance, (error) =>
        showError(error, { instanceId: instance }),
      );
    } finally {
      inFlight.current -= 1;
      if (inFlight.current === 0) setPressed(null);
    }
  }, [bridge, store, instance, showError]);

  return useMemo(
    () => ({
      status,
      supported: bridge.isSupported,
      busy,
      open: () => void open(),
    }),
    [status, bridge.isSupported, busy, open],
  );
}
