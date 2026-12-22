import { useQueryClient } from '@tanstack/react-query';
import { useEffect } from 'react';
import { useDaemon } from '@/ipc/DaemonProvider';
import { checkProxy, type ProxyReports } from '@/ipc/proxyChecks';
import { queryKeys } from '@/ipc/queryKeys';
import type { ProxyId } from '@/ipc/types';

/** How old a good result may get. */
export const CHECK_EVERY_MS = 5 * 60_000;
/** How soon to look again after a failed one: a passing hiccup shouldn't stay red for minutes. */
export const RETRY_AFTER_MS = 60_000;

/**
 * Keeps the latency of a running account's proxy fresh, by the test the person can run too, which
 * then asks Claude's site less often. It pauses while the window is hidden, and a result from any
 * test counts, so proxies shared between accounts aren't tested twice.
 */
export function useAutoProxyCheck(proxyId: ProxyId | null | undefined, isRunning: boolean): void {
  const client = useDaemon();
  const queries = useQueryClient();

  useEffect(() => {
    if (!proxyId || !isRunning) return;
    let timer: number | undefined;
    let isCurrent = true;

    const wait = () => {
      const report = queries.getQueryData<ProxyReports>(queryKeys.proxyReports)?.[proxyId];
      if (!report?.checkedAt) return 0;
      const age = Date.now() - new Date(report.checkedAt).getTime();
      return Math.max(0, (report.state === 'healthy' ? CHECK_EVERY_MS : RETRY_AFTER_MS) - age);
    };

    const schedule = () => {
      window.clearTimeout(timer);
      if (document.visibilityState === 'hidden') return;
      timer = window.setTimeout(run, wait());
    };

    const run = async () => {
      if (document.visibilityState === 'hidden') return;
      // Not asked for by the person, so a refusal stays quiet; what it means shows on the dot.
      await checkProxy(client, queries, proxyId, 'proxy.recheck').catch(() => {});
      if (isCurrent) {
        // A check that left no report must not spin; try again at the slower pace.
        const left = wait();
        timer = window.setTimeout(run, left > 0 ? left : RETRY_AFTER_MS);
      }
    };

    schedule();
    document.addEventListener('visibilitychange', schedule);
    return () => {
      isCurrent = false;
      window.clearTimeout(timer);
      document.removeEventListener('visibilitychange', schedule);
    };
  }, [client, queries, proxyId, isRunning]);
}
