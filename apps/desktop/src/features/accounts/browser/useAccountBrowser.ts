import { useQueryClient } from '@tanstack/react-query';
import { useCallback, useMemo, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { closeAccountBrowser, openAccountBrowser } from '@/ipc/browser';
import { useDaemon } from '@/ipc/DaemonProvider';
import { useBrowserStatus } from '@/ipc/queries';
import type { InstanceId } from '@/ipc/types';
import { showToast } from '@/ui/Toast';
import { browserHint, browserIsBusy, browserIsUnavailable } from './browserText';

export function useAccountBrowser(instance: InstanceId) {
  const { t } = useTranslation();
  const client = useDaemon();
  const cache = useQueryClient();
  const { data } = useBrowserStatus(instance);
  const showError = useErrorToast();
  const [pending, setPending] = useState(false);
  const inFlight = useRef(false);
  const status = data ?? null;
  const run = useCallback(
    async (operation: 'open' | 'close') => {
      if (inFlight.current) return;
      inFlight.current = true;
      setPending(true);
      try {
        const next = await (operation === 'open' ? openAccountBrowser : closeAccountBrowser)(
          client,
          cache,
          instance,
        );
        if (browserIsUnavailable(next)) {
          showToast({
            title: t(next.state === 'blocked' ? 'browser.blockedTitle' : 'browser.states.failed'),
            description: browserHint(next, t),
            tone: next.state === 'blocked' ? 'warn' : 'error',
          });
        }
      } catch (error) {
        showError(error, { instanceId: instance });
      } finally {
        inFlight.current = false;
        setPending(false);
      }
    },
    [client, cache, instance, showError, t],
  );
  return useMemo(
    () => ({
      status,
      busy: pending || browserIsBusy(status),
      open: () => void run('open'),
      close: () => void run('close'),
    }),
    [status, pending, run],
  );
}
