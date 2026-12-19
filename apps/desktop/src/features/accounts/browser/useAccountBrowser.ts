import { useCallback, useMemo, useRef, useState } from 'react';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { openAccountBrowser } from '@/ipc/browser';
import { useDaemon } from '@/ipc/DaemonProvider';
import type { InstanceId } from '@/ipc/types';

/** The account's browser, Google Chrome inside its Linux: `browser.open` shows it. */
export function useAccountBrowser(instance: InstanceId) {
  const client = useDaemon();
  const showError = useErrorToast();
  const [pending, setPending] = useState(false);
  const inFlight = useRef(false);
  const open = useCallback(async () => {
    if (inFlight.current) return;
    inFlight.current = true;
    setPending(true);
    try {
      await openAccountBrowser(client, instance);
    } catch (error) {
      showError(error, { instanceId: instance });
    } finally {
      inFlight.current = false;
      setPending(false);
    }
  }, [client, instance, showError]);
  return useMemo(() => ({ busy: pending, open: () => void open() }), [pending, open]);
}
