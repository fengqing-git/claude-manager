import { type QueryClient, useQueryClient } from '@tanstack/react-query';
import { useEffect, useRef } from 'react';
import { isAskingAbout } from '@/features/accounts/desktop/OpenElsewhereDialog';
import { useHost } from '@/ipc/DaemonProvider';
import { type DesktopStatus, desktopAppFor, isOpenElsewhere } from '@/ipc/desktopApp';
import { queryKeys } from '@/ipc/queryKeys';
import type { InstanceView } from '@/ipc/types';
import { useDialogs } from './dialogs';

const isRefusal = (status: DesktopStatus) =>
  status.phase === 'failed' && isOpenElsewhere(status.error);

/** Runs `run` once the accounts are in the cache, at once if they are; stopping cancels it. */
function onceAccountsKnown(cache: QueryClient, run: () => void): () => void {
  const isKnown = () => cache.getQueryData(queryKeys.instances) !== undefined;
  if (isKnown()) {
    run();
    return () => {};
  }
  const stop = cache.getQueryCache().subscribe(() => {
    if (!isKnown()) return;
    stop();
    run();
  });
  return stop;
}

/**
 * An app of an account the person opened, which another Claude Manager shows: however it was
 * opened, from a button, a link, the taskbar or the Mac's helper, the shell's status says so,
 * and this asks whether to close it there and open it here.
 */
export function useOpenElsewhere(): void {
  const host = useHost();
  const cache = useQueryClient();
  const dialogs = useDialogs();
  const latest = useRef(dialogs);
  latest.current = dialogs;

  useEffect(() => {
    const bridge = desktopAppFor(host);
    const isKnown = (status: DesktopStatus) =>
      cache
        .getQueryData<InstanceView[]>(queryKeys.instances)
        ?.some((view) => view.instance.id === status.instance);
    const ask = (status: DesktopStatus) => {
      const app = status.app ?? 'claude';
      if (!isKnown(status) || isAskingAbout(status.instance, app)) return;
      latest.current.open({ kind: 'openElsewhere', instanceId: status.instance, app });
      // Opened from the Dock or the taskbar, this window may be hidden or behind others.
      void host.showWindow();
    };
    const stopListening = bridge.onStatus((status) => {
      if (isRefusal(status)) ask(status);
    });
    // A refusal from before this window could ask, as when a click in the taskbar started the
    // app: the shell keeps it until it is answered. Read once the accounts are known, the list
    // is current and the refusal can be asked about; one dialog shows at a time.
    let isActive = true;
    const stopWaiting = onceAccountsKnown(cache, () => {
      bridge.statuses().then(
        (list) => {
          const status = list.find((each) => isRefusal(each) && isKnown(each));
          if (isActive && status) ask(status);
        },
        () => {},
      );
    });
    return () => {
      isActive = false;
      stopListening();
      stopWaiting();
    };
  }, [host, cache]);
}
